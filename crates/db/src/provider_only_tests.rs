//! Tests of [`crate::provider_only`]: that no way in is left, that nothing outlasts the last login through the provider for long, and
//! that an admin with a password stays.

use std::sync::{Arc, Barrier};

use proptest::prelude::*;
use stuffcloud_core::api_token::DAY_MS;
use stuffcloud_core::passkey::{PasskeyId, PasskeyName};
use stuffcloud_core::policy::Hold;
use stuffcloud_core::recovery::{CODE_BYTES, set_from};
use stuffcloud_core::scope::Scopes;
use stuffcloud_core::second_factor::SecondFactor;
use stuffcloud_core::session::{SessionAge, SignedInWith, Timeouts};
use stuffcloud_core::token::Token;
use stuffcloud_core::totp::{Secret, code_at, step_at};

use super::*;
use crate::auth::insert_session;
use crate::required_factors::hold_of;
use crate::{
    ActingSession, ActingToken, CheckedLogin, Confirmation, Credential, CredentialKind, Enrolment,
    IdentityLink, IdentityStepUp, IdentityUnlink, IssuedSecret, MailedReset, NewPasskey,
    NewSession, PasskeyAddition, PasskeyUse, PasskeyUseOutcome, PasswordChange, PasswordLogin,
    ProvidedAccount, ProviderLogin, ProviderPerson, ResetIssue, Rotation, SecondStep, Session,
    SessionLookup, SessionStart, StepUpOutcome, TokenFields, TokenHash, TokenLookup, TokenWrite,
    recovery_entry, token_hash,
};

const T: Timeouts = Timeouts {
    idle_ms: 400 * DAY_MS,
    absolute_ms: 400 * DAY_MS,
};
const NOW: i64 = 1_763_510_400_000;
const WEEK: i64 = 7 * DAY_MS;
const ISSUER: &str = "https://id.example.com/app/";
const OTHER: &str = "https://login.example.org";
const HOST: &str = "app.example.com";
const PASSWORD: &str = "a stored hash";
const SECRET: [u8; 20] = *b"12345678901234567890";

fn db() -> (tempfile::TempDir, Arc<Database>) {
    let dir = tempfile::tempdir().unwrap();
    let db = crate::tests::migrated(&dir.path().join("provider-only.sqlite3"));
    configure(&db, ISSUER);
    (dir, Arc::new(db))
}

fn write_group(db: &Database, key: &str, body: &str) {
    let _outcome = db
        .put(
            "settings",
            key,
            body,
            &Preconditions::default(),
            &ctx(NOW, false),
        )
        .unwrap();
}

fn configure(db: &Database, issuer: &str) {
    write_group(
        db,
        "oidc",
        &format!(r#"{{"name":"Login","issuer":"{issuer}"}}"#),
    );
}

fn days(db: &Database, access_days: u16, new_accounts: bool) {
    write_group(
        db,
        "provider-only",
        &format!(r#"{{"access_days":{access_days},"new_accounts":{new_accounts}}}"#),
    );
}

const fn ctx(now: i64, dry_run: bool) -> WriteContext {
    WriteContext {
        now,
        actor: None,
        dry_run,
    }
}

fn hash(byte: u8) -> TokenHash {
    token_hash(&Token::from_bytes([byte; 32]))
}

fn rotation(byte: u8) -> Rotation {
    Rotation {
        token_hash: hash(byte),
        csrf_hash: hash(byte.wrapping_add(100)),
    }
}

fn new_session(user_id: i64, byte: u8) -> NewSession {
    NewSession {
        user_id,
        token_hash: hash(byte),
        csrf_hash: hash(byte.wrapping_add(100)),
        replaces: None,
        max_per_user: None,
    }
}

fn start(byte: u8) -> SessionStart {
    SessionStart {
        tokens: rotation(byte),
        replaces: None,
        max_per_user: None,
    }
}

fn name(login: &str) -> Login {
    Login::parse(login).unwrap()
}

const fn person(subject: &str) -> ProviderPerson<'_> {
    ProviderPerson {
        issuer: ISSUER,
        subject,
        role: None,
        proven_at: None,
    }
}

/// An account with a password.
fn local(db: &Database, login: &str, role: Role) -> i64 {
    let id = db
        .create_user(login, UserKind::Person, role, None, 1)
        .unwrap()
        .id;
    let _ended = db.set_password(id, PASSWORD, None, 1).unwrap();
    id
}

/// Links the account with the provider, where the subject is its login name.
fn link(db: &Database, id: i64, subject: &str) {
    let session = db.create_session(&new_session(id, 250), &T, NOW).unwrap();
    let linked = db
        .link_identity(id, &person(subject), session.id, &rotation(250), NOW)
        .unwrap();
    assert!(matches!(linked, IdentityLink::Linked(_)));
    assert!(db.end_session(session.id, NOW).unwrap());
}

/// An account with a password that is linked with the provider.
fn linked(db: &Database, login: &str, role: Role) -> i64 {
    let id = local(db, login, role);
    link(db, id, login);
    id
}

fn add_app(db: &Database, id: i64, codes: usize) {
    let secret = Secret::from_bytes(SECRET);
    let code = code_at(&secret, u64::try_from(step_at(NOW / 1000)).unwrap());
    let entries: Vec<_> = set_from(&std::array::from_fn(|byte| {
        [u8::try_from(byte).unwrap(); CODE_BYTES]
    }))
    .iter()
    .take(codes)
    .map(|code| recovery_entry(code, [9; 16]))
    .collect();
    let _started = db.begin_totp(id, &secret, None, NOW).unwrap();
    assert!(matches!(
        db.confirm_totp(id, &code, &entries, None, None, NOW)
            .unwrap(),
        Confirmation::Confirmed { .. }
    ));
}

fn new_passkey(user_id: i64, byte: u8) -> NewPasskey {
    NewPasskey {
        user_id,
        public_id: PasskeyId::from_bytes([byte; 16]),
        credential_id: vec![byte; 16],
        public_key: vec![byte],
        user_handle: vec![7; 64],
        rp_id: HOST.to_owned(),
        name: PasskeyName::parse("Phone").unwrap(),
        sign_count: 0,
        backup_eligible: true,
        backed_up: false,
        transports: Vec::new(),
    }
}

fn add_passkey(db: &Database, id: i64, byte: u8) -> PasskeyUse {
    let session = db.create_session(&new_session(id, 251), &T, NOW).unwrap();
    let added = db
        .add_passkey(&new_passkey(id, byte), &[], session.id, &rotation(251), NOW)
        .unwrap();
    let PasskeyAddition::Added { passkey, .. } = added else {
        panic!("{added:?}");
    };
    assert!(db.end_session(session.id, NOW).unwrap());
    PasskeyUse {
        passkey_id: passkey.id,
        user_id: id,
        sign_count: 0,
        backed_up: false,
    }
}

fn add_token(db: &Database, id: i64, byte: u8) -> ActingToken {
    let made = db
        .put_token(
            id,
            &format!("token-{byte}"),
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
            &ctx(NOW, false),
        )
        .unwrap();
    let TokenWrite::Written(made) = made else {
        panic!("{made:?}");
    };
    ActingToken {
        id: made.current.id,
        hash: hash(byte),
    }
}

fn put_as(
    db: &Database,
    login: &str,
    provider_only: bool,
    own_id: Option<i64>,
    ctx: &WriteContext,
) -> SignInWrite {
    db.put_account_sign_in(
        &name(login),
        AccountSignIn { provider_only },
        own_id,
        &Preconditions::default(),
        ctx,
    )
    .unwrap()
}

fn restrict(db: &Database, login: &str) -> SignInWrite {
    let done = put_as(db, login, true, None, &ctx(NOW, false));
    assert!(matches!(
        done,
        SignInWrite::Written {
            change: Change::Updated,
            ..
        }
    ));
    done
}

fn lift(db: &Database, login: &str, now: i64) -> SignInWrite {
    let done = put_as(db, login, false, None, &ctx(now, false));
    assert!(matches!(
        done,
        SignInWrite::Written {
            change: Change::Updated,
            ..
        }
    ));
    done
}

fn enter(db: &Database, subject: &str, byte: u8, now: i64) -> ProviderLogin {
    db.complete_provider_login(&person(subject), None, &start(byte), &T, now)
        .unwrap()
}

fn entered(outcome: ProviderLogin) -> Session {
    match outcome {
        ProviderLogin::LoggedIn { session, .. } => session,
        other => panic!("{other:?}"),
    }
}

fn number(db: &Database, sql: &str) -> i64 {
    let conn = db.lock().unwrap();
    conn.query_row(sql, [], |row| row.get(0)).unwrap()
}

/// How many rows every table has.
fn sizes(db: &Database) -> Vec<i64> {
    [
        "users",
        "credentials",
        "passkeys",
        "recovery_codes",
        "password_resets",
        "second_factor_challenges",
        "sessions",
        "api_tokens",
        "audit_log",
        "sign_in_changes",
    ]
    .iter()
    .map(|table| number(db, &format!("SELECT COUNT(*) FROM {table}")))
    .collect()
}

fn actions(db: &Database, wanted: &str) -> usize {
    let rows = db.audit_log().unwrap();
    rows.iter().filter(|row| row.action == wanted).count()
}

fn set_seen(db: &Database, id: i64, at: Option<i64>) {
    let conn = db.lock().unwrap();
    let _rows = conn
        .execute(
            "UPDATE users SET provider_seen_at = ?1 WHERE id = ?2",
            params![at, id],
        )
        .unwrap();
}

/// Every way to log in, to confirm a session or to get another way in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Way {
    Password,
    SecondStep,
    Passkey,
    PasskeyAfterPassword,
    AnySession,
    PasswordStepUp,
    PasskeyStepUp,
    SetPassword,
    ChangePassword,
    LinkOfOperator,
    LinkOfAdmin,
    LinkByMail,
    RedeemLink,
    BeginApp,
    ConfirmApp,
    AddPasskey,
    Provider,
    ProviderStepUp,
}

impl Way {
    const ALL: [Self; 18] = [
        Self::Password,
        Self::SecondStep,
        Self::Passkey,
        Self::PasskeyAfterPassword,
        Self::AnySession,
        Self::PasswordStepUp,
        Self::PasskeyStepUp,
        Self::SetPassword,
        Self::ChangePassword,
        Self::LinkOfOperator,
        Self::LinkOfAdmin,
        Self::LinkByMail,
        Self::RedeemLink,
        Self::BeginApp,
        Self::ConfirmApp,
        Self::AddPasskey,
        Self::Provider,
        Self::ProviderStepUp,
    ];

    const fn is_of_the_provider(self) -> bool {
        matches!(self, Self::Provider | Self::ProviderStepUp)
    }

    /// Runs the way for alice. Everything that a request learnt before its write (a password that was right, a signature that was
    /// checked) is from before `between`, as when an admin restricts the account in that moment. Whether it did what it is for.
    #[expect(clippy::too_many_lines, reason = "one arm for each way")]
    fn works(self, between: impl FnOnce(&Database)) -> bool {
        let (_dir, db) = db();
        let root = local(&db, "root", Role::Admin);
        let id = linked(&db, "alice", Role::User);
        let _rows = db
            .lock()
            .unwrap()
            .execute(
                "UPDATE users SET email = 'alice@example.org' WHERE id = ?1",
                [id],
            )
            .unwrap();
        let passkey = match self {
            Self::Passkey | Self::PasskeyAfterPassword | Self::PasskeyStepUp => {
                Some(add_passkey(&db, id, 30))
            }
            _ => None,
        };
        if self == Self::SecondStep {
            add_app(&db, id, 0);
        }
        if matches!(self, Self::SecondStep | Self::PasskeyAfterPassword) {
            let _until = db.create_challenge(id, &hash(60), NOW).unwrap();
        }
        let secret = Secret::from_bytes(SECRET);
        let step = u64::try_from(step_at(NOW / 1000)).unwrap();
        if self == Self::RedeemLink {
            let link = db.issue_password_reset(&name("alice"), &hash(61), None, NOW + 9, NOW);
            assert!(matches!(link, Ok(ResetIssue::Issued(_))));
        }
        if self == Self::ConfirmApp {
            assert_eq!(
                db.begin_totp(id, &secret, None, NOW).unwrap(),
                Enrolment::Started
            );
        }
        between(&db);
        // A session through the provider, which exists on either side.
        let own = entered(enter(&db, "alice", 70, NOW));
        let mut errors = Vec::new();
        let mut fine = |result: Result<bool, DbError>| match result {
            Ok(done) => done,
            Err(error) => {
                errors.push(error.to_string());
                false
            }
        };
        let done = match self {
            Self::Password => fine(
                db.complete_password_login(
                    &CheckedLogin {
                        session: &new_session(id, 80),
                        challenge: &hash(81),
                        verified: PASSWORD,
                        rehash: None,
                        is_usable: &|_| true,
                    },
                    &T,
                    NOW,
                )
                .map(|login| matches!(login, PasswordLogin::Session(_))),
            ),
            Self::SecondStep => fine(
                db.complete_second_step(
                    &hash(60),
                    &SecondFactor::Totp(code_at(&secret, step.saturating_add(1))),
                    &new_session(id, 80),
                    &T,
                    NOW + 30_000,
                )
                .map(|step| matches!(step, SecondStep::LoggedIn { .. })),
            ),
            Self::Passkey | Self::PasskeyAfterPassword => {
                let challenge = (self == Self::PasskeyAfterPassword).then(|| hash(60));
                fine(
                    db.complete_passkey_login(
                        &passkey.unwrap(),
                        challenge.as_ref(),
                        &new_session(id, 80),
                        &T,
                        NOW,
                    )
                    .map(|login| matches!(login, PasskeyUseOutcome::Accepted(_))),
                )
            }
            Self::AnySession => {
                let made = db.create_session(&new_session(id, 80), &T, NOW);
                fine(made.map(|_session| true))
            }
            Self::PasswordStepUp => {
                // Also when a caller takes "it has no password" for a check that passed.
                let hash_now = db.password_hash(id).unwrap();
                fine(
                    db.step_up(own.id, id, hash_now.as_deref(), None, None, NOW)
                        .map(|outcome| matches!(outcome, StepUpOutcome::Granted { .. })),
                )
            }
            Self::PasskeyStepUp => fine(
                db.step_up_with_passkey(own.id, &passkey.unwrap(), &rotation(71), NOW)
                    .map(|outcome| outcome == PasskeyUseOutcome::Accepted(())),
            ),
            Self::SetPassword => fine(db.set_password(id, "new", None, NOW).map(|_ended| true)),
            Self::ChangePassword => fine(
                db.change_password(id, PASSWORD, "new", Some(own.id), NOW)
                    .map(|change| matches!(change, PasswordChange::Changed { .. })),
            ),
            Self::LinkOfOperator | Self::LinkOfAdmin => {
                let by = (self == Self::LinkOfAdmin).then_some((root, "user:1/session"));
                fine(
                    db.issue_password_reset(&name("alice"), &hash(82), by, NOW + 9, NOW)
                        .map(|issue| matches!(issue, ResetIssue::Issued(_))),
                )
            }
            Self::LinkByMail => fine(
                db.issue_password_reset_for_mail(
                    &Identifier::Login(name("alice")),
                    &hash(82),
                    NOW + 9,
                    NOW,
                    0,
                )
                .map(|mail| matches!(mail, MailedReset::Issued { .. })),
            ),
            Self::RedeemLink => fine(
                db.redeem_password_reset(&hash(61), "new", false, NOW)
                    .map(|user| user.is_some()),
            ),
            Self::BeginApp => fine(
                db.begin_totp(id, &secret, Some(own.id), NOW)
                    .map(|enrolment| enrolment == Enrolment::Started),
            ),
            Self::ConfirmApp => fine(
                db.confirm_totp(id, &code_at(&secret, step), &[], None, None, NOW)
                    .map(|outcome| matches!(outcome, Confirmation::Confirmed { .. })),
            ),
            Self::AddPasskey => fine(
                db.add_passkey(&new_passkey(id, 31), &[], own.id, &rotation(71), NOW)
                    .map(|added| matches!(added, PasskeyAddition::Added { .. })),
            ),
            Self::Provider => fine(
                db.complete_provider_login(&person("alice"), None, &start(80), &T, NOW)
                    .map(|login| matches!(login, ProviderLogin::LoggedIn { .. })),
            ),
            Self::ProviderStepUp => fine(
                db.step_up_with_identity(id, own.id, (ISSUER, "alice"), NOW, &rotation(71), NOW)
                    .map(|outcome| outcome == IdentityStepUp::Accepted),
            ),
        };
        // A refusal is no failure of the server.
        for error in errors {
            assert_eq!(error, DbError::ProviderOnly.to_string(), "{self:?}");
        }
        done
    }
}

/// Every way in and every way to set one up, against the restriction: before it, with it, and after it was lifted. What a request had
/// checked before the restriction is worth nothing after it.
#[test]
fn only_the_provider_opens_a_restricted_account() {
    for way in Way::ALL {
        assert!(way.works(|_db| ()), "{way:?}: not restricted");
        assert_eq!(
            way.works(|db| {
                let _done = restrict(db, "alice");
            }),
            way.is_of_the_provider(),
            "{way:?}: restricted"
        );
        // What it had is gone; what can be set up again without it can be.
        let again = way.is_of_the_provider()
            || matches!(
                way,
                Way::AnySession
                    | Way::PasswordStepUp
                    | Way::SetPassword
                    | Way::LinkOfOperator
                    | Way::LinkOfAdmin
                    | Way::BeginApp
                    | Way::AddPasskey
            );
        assert_eq!(
            way.works(|db| {
                let _done = restrict(db, "alice");
                let _done = lift(db, "alice", NOW);
            }),
            again,
            "{way:?}: lifted"
        );
    }
}

/// The database refuses it whoever writes: a way in that is added later cannot forget to ask.
#[test]
fn the_database_itself_refuses_another_way_in() {
    let (_dir, db) = db();
    let alice = linked(&db, "alice", Role::User);
    let bob = linked(&db, "bob", Role::User);
    let _done = restrict(&db, "alice");
    let statements = [
        "INSERT INTO credentials (user_id, kind, data, created_at) VALUES (?1, 'password', 'x', 1)",
        "INSERT INTO credentials (user_id, kind, data, created_at) VALUES (?1, 'password', 'x', 1)
         ON CONFLICT (user_id) WHERE kind = 'password' DO UPDATE SET data = 'y'",
        "INSERT INTO credentials (user_id, kind, data, created_at) VALUES (?1, 'totp', 'x', 1)",
        "INSERT INTO passkeys (user_id, public_id, credential_id, public_key, user_handle, rp_id, name,
                               sign_count, backup_eligible, backed_up, transports, created_at, updated_at)
         VALUES (?1, lower(hex(randomblob(16))), randomblob(16), x'01', randomblob(64), 'app.example.com', 'Phone', 0, 0, 0, '', 1, 1)",
        "INSERT INTO password_resets (token_hash, user_id, created_at, expires_at, origin)
         VALUES (randomblob(32), ?1, 1, 2, 'operator')",
        "INSERT INTO sessions (token_hash, csrf_hash, user_id, created_at, last_seen_at, signed_in_with)
         VALUES (randomblob(32), randomblob(32), ?1, 1, 1, 'password')",
        "INSERT INTO sessions (token_hash, csrf_hash, user_id, created_at, last_seen_at, signed_in_with)
         VALUES (randomblob(32), randomblob(32), ?1, 1, 1, 'passkey')",
        "INSERT INTO sessions (token_hash, csrf_hash, user_id, created_at, last_seen_at)
         VALUES (randomblob(32), randomblob(32), ?1, 1, 1)",
    ];
    let run = |sql: &str, id: i64| -> Result<(), DbError> {
        let conn = db.lock().unwrap();
        let tx = conn.unchecked_transaction()?;
        // Bob has a password; the one of the statement is to be his only one.
        if !sql.contains("ON CONFLICT") {
            let _rows = tx.execute("DELETE FROM credentials WHERE user_id = ?1", [bob])?;
        }
        let _rows = tx.execute(sql, [id])?;
        Ok(())
    };
    for sql in statements {
        run(sql, bob).unwrap();
        assert!(
            matches!(run(sql, alice), Err(DbError::ProviderOnly)),
            "{sql}"
        );
    }
    run(
        "INSERT INTO sessions (token_hash, csrf_hash, user_id, created_at, last_seen_at, signed_in_with)
         VALUES (randomblob(32), randomblob(32), ?1, 1, 1, 'provider')",
        alice,
    )
    .unwrap();
    // Every other error of the database stays what it is, also one of a constraint.
    let other = run("INSERT INTO users (id) VALUES (?1)", 77).unwrap_err();
    assert!(matches!(other, DbError::Sqlite(_)));
    let service = number(
        &db,
        "SELECT count(*) FROM users WHERE provider_only_since IS NOT NULL",
    );
    assert_eq!(service, 1);
}

/// The message alone, or another error with it, is not the refusal.
#[test]
fn only_the_refusal_of_a_trigger_is_taken_for_one() {
    let failure = |code: i32, message: Option<&str>| {
        DbError::from(rusqlite::Error::SqliteFailure(
            rusqlite::ffi::Error::new(code),
            message.map(str::to_owned),
        ))
    };
    let trigger = rusqlite::ffi::SQLITE_CONSTRAINT_TRIGGER;
    assert!(matches!(
        failure(trigger, Some("provider-only")),
        DbError::ProviderOnly
    ));
    for other in [
        failure(trigger, Some("another trigger")),
        failure(trigger, None),
        failure(
            rusqlite::ffi::SQLITE_CONSTRAINT_CHECK,
            Some("provider-only"),
        ),
        DbError::from(rusqlite::Error::QueryReturnedNoRows),
    ] {
        assert!(matches!(other, DbError::Sqlite(_)), "{other}");
    }
}

/// The session of another way is refused before anything is written, also without the trigger.
#[test]
fn a_session_says_so_before_the_database_does() {
    let (_dir, db) = db();
    let alice = linked(&db, "alice", Role::User);
    let _done = restrict(&db, "alice");
    let conn = db.lock().unwrap();
    conn.execute_batch("DROP TRIGGER sessions_of_provider_only")
        .unwrap();
    let tx = conn.unchecked_transaction().unwrap();
    for (way, allowed) in [
        (SignedInWith::Password, false),
        (SignedInWith::Passkey, false),
        (SignedInWith::Provider, true),
    ] {
        let made = insert_session(&tx, &new_session(alice, 9), way, &T, NOW);
        assert_eq!(made.is_ok(), allowed, "{way:?}");
        if !allowed {
            assert!(matches!(made, Err(DbError::ProviderOnly)));
        }
    }
}

/// An account with every way in there is, next to another one with some; its id.
fn with_every_way_in(db: &Database) -> i64 {
    let _root = local(db, "root", Role::Admin);
    let alice = linked(db, "alice", Role::User);
    let bob = local(db, "bob", Role::User);
    let _used = add_passkey(db, alice, 30);
    let _used = add_passkey(db, alice, 32);
    let _used = add_passkey(db, bob, 33);
    add_app(db, alice, 4);
    let _rows = db
        .lock()
        .unwrap()
        .execute(
            "UPDATE recovery_codes SET used_at = 5 WHERE id = (SELECT min(id) FROM recovery_codes)",
            [],
        )
        .unwrap();
    let _until = db.create_challenge(alice, &hash(60), NOW).unwrap();
    for login in ["alice", "bob"] {
        let byte = if login == "bob" { 62 } else { 61 };
        let issued = db.issue_password_reset(&name(login), &hash(byte), None, NOW + 1, NOW);
        assert!(matches!(issued, Ok(ResetIssue::Issued(_))));
    }
    let _first = db.create_session(&new_session(alice, 1), &T, NOW).unwrap();
    let _second = db.create_session(&new_session(alice, 2), &T, NOW).unwrap();
    let _others = db.create_session(&new_session(bob, 3), &T, NOW).unwrap();
    let _token = add_token(db, alice, 5);
    alice
}

#[test]
fn the_restriction_removes_every_other_way_in_and_says_which() {
    let (_dir, db) = db();
    let alice = with_every_way_in(&db);
    let before = sizes(&db);

    let dry = put_as(&db, "alice", true, None, &ctx(NOW, true));
    assert_eq!(sizes(&db), before, "a dry run changes nothing");
    assert_eq!(db.provider_access(alice).unwrap(), None);
    let done = put_as(
        &db,
        "alice",
        true,
        None,
        &WriteContext {
            actor: Some("user:1/session".to_owned()),
            ..ctx(NOW, false)
        },
    );
    assert_eq!(dry, done, "the dry run says it");
    let SignInWrite::Written {
        change,
        previous,
        current,
        removed,
        ended_sessions,
        revoked,
        waiting_tokens,
        continuing_tokens,
        factor_left_to_provider,
    } = done
    else {
        panic!("it was not written");
    };
    assert_eq!(change, Change::Updated);
    assert_eq!(previous.provider_access, None);
    let access = ProviderAccess {
        since: NOW,
        vouched_at: Some(NOW),
        lasts: WEEK,
    };
    assert_eq!(current.provider_access, Some(access));
    assert_eq!(current.updated_at, NOW);
    assert!(!current.has_password && !current.second_factor);
    assert_eq!(
        removed,
        RemovedWays {
            password: true,
            authenticator: true,
            recovery_codes: 3,
            passkeys: 2,
            reset_link: true
        }
    );
    assert_eq!(
        (ended_sessions, waiting_tokens, continuing_tokens),
        (2, 0, 0)
    );
    assert_eq!(revoked, []);
    assert!(!factor_left_to_provider, "nobody asked for one");
    // Nothing of alice is left but her link and her token; bob has everything.
    for (table, left) in [
        ("credentials", 2),
        ("passkeys", 1),
        ("recovery_codes", 0),
        ("second_factor_challenges", 0),
        ("password_resets", 1),
        ("sessions", 1),
        ("api_tokens", 1),
        ("oidc_identities", 1),
    ] {
        let count = number(&db, &format!("SELECT COUNT(*) FROM {table}"));
        assert_eq!(count, left, "{table}");
    }
    let row = db
        .audit_log()
        .unwrap()
        .into_iter()
        .find(|row| row.action == RESTRICTED_TO_PROVIDER)
        .unwrap();
    assert_eq!(row.actor.as_deref(), Some("user:1/session"));
    assert_eq!((row.kind.as_str(), row.key), ("user", alice.to_string()));
    assert_eq!(row.category, "security");
    assert_eq!(actions(&db, SESSIONS_ENDED_BY_PROVIDER_ONLY), 1);
    let kind = |kind: &str| {
        number(
            &db,
            &format!(
                "SELECT COUNT(*) FROM sign_in_changes WHERE kind = '{kind}' AND user_id = {alice}"
            ),
        )
    };
    assert_eq!(
        (kind("provider_only_on"), kind("provider_only_off")),
        (1, 0)
    );
}

#[test]
fn restricting_twice_changes_nothing() {
    let (_dir, db) = db();
    let _alice = with_every_way_in(&db);
    let first = restrict(&db, "alice");
    let SignInWrite::Written { current, .. } = first else {
        panic!("it was not written");
    };
    let _own = entered(enter(&db, "alice", 9, NOW));
    let again = put_as(&db, "alice", true, None, &ctx(NOW + 1, false));
    let SignInWrite::Written {
        change,
        removed,
        ended_sessions,
        current: unchanged,
        ..
    } = again
    else {
        panic!("it was not written");
    };
    assert_eq!(change, Change::Unchanged);
    assert_eq!((removed, ended_sessions), (RemovedWays::default(), 0));
    assert_eq!(unchanged, current);
    assert_eq!(actions(&db, RESTRICTED_TO_PROVIDER), 1);
}

/// What an account does not have is not said to be removed: a pending app, a link that expired or comes from the future.
#[test]
fn what_did_not_work_is_not_counted_and_goes_too() {
    for (expires_at, created_at, works) in [
        (NOW, NOW - 10, false),
        (NOW + 1, NOW - 10, true),
        (NOW + 9_000_000, NOW + 60_000, true),
        (NOW + 9_000_000, NOW + 60_001, false),
    ] {
        let (_dir, db) = db();
        let alice = linked(&db, "alice", Role::User);
        let secret = Secret::from_bytes(SECRET);
        let _started = db.begin_totp(alice, &secret, None, NOW).unwrap();
        let issued =
            db.issue_password_reset(&name("alice"), &hash(61), None, expires_at, created_at);
        assert!(matches!(issued, Ok(ResetIssue::Issued(_))));
        let done = restrict(&db, "alice");
        let SignInWrite::Written { removed, .. } = done else {
            panic!("it was not written");
        };
        let wanted = RemovedWays {
            password: true,
            reset_link: works,
            ..RemovedWays::default()
        };
        assert_eq!(removed, wanted, "{expires_at} {created_at}");
        assert_eq!(number(&db, "SELECT COUNT(*) FROM credentials"), 0);
        assert_eq!(number(&db, "SELECT COUNT(*) FROM password_resets"), 0);
    }
}

fn session_lives(db: &Database, byte: u8, now: i64) -> bool {
    matches!(
        db.find_session(&hash(byte), &T, now).unwrap(),
        SessionLookup::Active(_)
    )
}

fn token_works(db: &Database, byte: u8, now: i64) -> bool {
    match db.find_token(&hash(byte), now).unwrap() {
        TokenLookup::Active(_) => true,
        TokenLookup::Waiting(_) => false,
        other => panic!("{other:?}"),
    }
}

/// A session and a token of a restricted account work until the last login through the provider is too long ago, to the millisecond,
/// where a request is authenticated and again inside each write.
#[test]
fn nothing_outlasts_the_last_login_through_the_provider() {
    let (_dir, db) = db();
    let alice = linked(&db, "alice", Role::User);
    let bob = linked(&db, "bob", Role::User);
    let _done = restrict(&db, "alice");
    let own = entered(enter(&db, "alice", 1, NOW));
    let _others = entered(enter(&db, "bob", 2, NOW));
    let token = add_token(&db, alice, 5);
    let of_bob = add_token(&db, bob, 6);
    let end = NOW + WEEK;
    let writes = |credential: Credential, now: i64| {
        let caller = db.acting_as(credential, now);
        match caller.check_caller() {
            Ok(()) => true,
            Err(DbError::CredentialEnded(_)) => false,
            Err(other) => panic!("{other}"),
        }
    };
    let of_session = || {
        Credential::Session(ActingSession {
            id: own.id,
            token_hash: own.token_hash,
            expires_at: i64::MAX,
            held: Hold::None,
        })
    };
    let of_token = |token: ActingToken| Credential::Token {
        token,
        permissions: Scopes::parse(["sites:write"]).unwrap(),
        lacked_factor: false,
    };
    for (now, works) in [
        (NOW, true),
        (end - 1, true),
        (end, false),
        (NOW - 60_000, true),
        (NOW - 60_001, false),
    ] {
        assert_eq!(writes(of_session(), now), works, "session: {now}");
        assert_eq!(writes(of_token(token), now), works, "token: {now}");
        assert_eq!(db.session_goes_on(&own, &T, now).unwrap(), works, "{now}");
        assert!(writes(of_token(of_bob), now), "only restricted accounts");
        assert_eq!(token_works(&db, 5, now), works, "{now}");
        assert!(token_works(&db, 6, now));
    }
    // The look-up of the token while the clock was behind took the login for one from the future.
    assert_eq!(seen(&db, alice), None);
    set_seen(&db, alice, Some(NOW));
    assert!(session_lives(&db, 1, end - 1));
    let kind = |credential| match db.acting_as(credential, end).check_caller() {
        Err(DbError::CredentialEnded(kind)) => kind,
        other => panic!("{other:?}"),
    };
    assert_eq!(kind(of_session()), CredentialKind::Session);
    assert_eq!(kind(of_token(token)), CredentialKind::Token);

    // The session goes like one that timed out. The token stays and waits, and its use is not written down.
    let used = |db: &Database| {
        number(
            db,
            &format!(
                "SELECT coalesce(last_used_at, 0) FROM api_tokens WHERE id = {}",
                token.id
            ),
        )
    };
    let last_use = used(&db);
    let gone = db.find_session(&hash(1), &T, end).unwrap();
    assert_eq!(gone, SessionLookup::Expired(SessionAge::AbsoluteExpired));
    assert_eq!(
        db.find_session(&hash(1), &T, end).unwrap(),
        SessionLookup::Unknown
    );
    assert_eq!(actions(&db, "session.expired"), 1);
    assert!(session_lives(&db, 2, end));
    let TokenLookup::Waiting(waiting) = db.find_token(&hash(5), end + DAY_MS).unwrap() else {
        panic!("it does not wait");
    };
    assert_eq!(waiting.id, token.id);
    assert_eq!(used(&db), last_use);

    // The next login through the provider wakes it.
    let _session = entered(enter(&db, "alice", 3, end + DAY_MS));
    assert!(token_works(&db, 5, end + DAY_MS));
    assert!(token_works(&db, 5, end + DAY_MS + WEEK - 1));
    assert!(!token_works(&db, 5, end + DAY_MS + WEEK));
}

/// A session that is over is refused while its row cannot be deleted.
#[test]
fn a_session_that_is_over_is_refused_while_the_database_is_locked() {
    let (dir, db) = db();
    let _alice = linked(&db, "alice", Role::User);
    let _done = restrict(&db, "alice");
    let _own = entered(enter(&db, "alice", 1, NOW));
    let other = Connection::open(dir.path().join("provider-only.sqlite3")).unwrap();
    other.execute_batch("BEGIN IMMEDIATE").unwrap();
    for _again in 0..2 {
        let mut failed = 0;
        let found = db
            .find_session_noting(&hash(1), &T, NOW + WEEK, |_error| failed += 1)
            .unwrap();
        assert_eq!(found, SessionLookup::Expired(SessionAge::AbsoluteExpired));
        assert_eq!(failed, 1);
    }
    // One that is not over is found all the same.
    let found = db
        .find_session_noting(&hash(1), &T, NOW + WEEK - 1, |_error| ())
        .unwrap();
    assert!(matches!(found, SessionLookup::Active(_)));
    other.execute_batch("ROLLBACK").unwrap();
    assert!(!session_lives(&db, 1, NOW + WEEK));
    assert_eq!(number(&db, "SELECT COUNT(*) FROM sessions"), 0);
}

/// A login, a confirmation and a link at the provider count, and nothing else does.
#[test]
fn what_the_provider_vouches_for() {
    let (_dir, db) = db();
    let alice = local(&db, "alice", Role::User);
    let seen = || seen(&db, alice);
    let own = db.create_session(&new_session(alice, 1), &T, NOW).unwrap();
    assert_eq!(seen(), None);
    let linked = db.link_identity(alice, &person("alice"), own.id, &rotation(1), NOW + 1);
    assert!(matches!(linked, Ok(IdentityLink::Linked(_))));
    assert_eq!(seen(), Some(NOW + 1));
    let _session = db
        .create_session(&new_session(alice, 2), &T, NOW + 2)
        .unwrap();
    assert_eq!(seen(), Some(NOW + 1));
    let _session = entered(enter(&db, "alice", 3, NOW + 3));
    assert_eq!(seen(), Some(NOW + 3));
    let step_up = |subject: &str, now: i64| {
        db.step_up_with_identity(alice, own.id, (ISSUER, subject), NOW, &rotation(4), now)
            .unwrap()
    };
    assert_eq!(step_up("somebody", NOW + 4), IdentityStepUp::NotLinked);
    assert_eq!(seen(), Some(NOW + 3));
    assert_eq!(step_up("alice", NOW + 5), IdentityStepUp::Accepted);
    assert_eq!(seen(), Some(NOW + 5));
}

/// Sessions from before do not come back with a login, also those that nobody looked up while they were over.
#[test]
fn a_login_brings_no_old_session_back() {
    for (later, survives) in [(WEEK - 1, true), (WEEK, false)] {
        let (_dir, db) = db();
        let _alice = linked(&db, "alice", Role::User);
        let _done = restrict(&db, "alice");
        let _old = entered(enter(&db, "alice", 1, NOW));
        let _new = entered(enter(&db, "alice", 2, NOW + later));
        assert_eq!(session_lives(&db, 1, NOW + later), survives, "{later}");
        assert!(session_lives(&db, 2, NOW + later));
        let ended = actions(&db, SESSIONS_ENDED_BY_PROVIDER_ONLY);
        assert_eq!(ended, usize::from(!survives));
    }
}

/// A clock that was years ahead for one login does not open the account for years, and the next login puts it right.
#[test]
fn a_clock_that_was_ahead_costs_a_login_and_no_more() {
    let (_dir, db) = db();
    let alice = linked(&db, "alice", Role::User);
    let _done = restrict(&db, "alice");
    let _token = add_token(&db, alice, 5);
    let ahead = NOW + 4_000 * DAY_MS;
    let _own = entered(enter(&db, "alice", 1, ahead));
    assert!(!token_works(&db, 5, NOW + 1));
    assert!(!session_lives(&db, 1, NOW + 1));
    let _own = entered(enter(&db, "alice", 2, NOW + 2));
    assert!(token_works(&db, 5, NOW + 2) && session_lives(&db, 2, NOW + 2));
    assert!(!token_works(&db, 5, NOW + 2 + WEEK));
}

/// When the provider last vouched for an account, as it is stored.
fn seen(db: &Database, id: i64) -> Option<i64> {
    let conn = db.lock().unwrap();
    conn.query_row(
        "SELECT provider_seen_at FROM users WHERE id = ?1",
        [id],
        |row| row.get(0),
    )
    .unwrap()
}

/// Who sees a login that lies in the future.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Sees {
    Cleaning,
    Token,
    Session,
}

/// The clock is 30 days ahead for a login and put right; the person is locked at the provider. When the time of that login comes, it does
/// not count after all: whoever saw it in between has forgotten it for good.
#[test]
fn a_login_from_the_future_does_not_count_when_its_time_comes() {
    let ahead = NOW + 30 * DAY_MS;
    for sees in [Sees::Cleaning, Sees::Token, Sees::Session] {
        let (_dir, db) = db();
        let alice = linked(&db, "alice", Role::User);
        let _done = restrict(&db, "alice");
        let _token = add_token(&db, alice, 5);
        let _own = entered(enter(&db, "alice", 1, ahead));
        assert_eq!(seen(&db, alice), Some(ahead));
        match sees {
            Sees::Cleaning => assert_eq!(db.forget_future_logins(NOW + 1).unwrap(), 1),
            Sees::Token => assert!(!token_works(&db, 5, NOW + 1)),
            Sees::Session => assert!(!session_lives(&db, 1, NOW + 1)),
        }
        assert_eq!(seen(&db, alice), None, "{sees:?}");
        for now in [ahead - 60_000, ahead, ahead + 1, ahead + WEEK] {
            assert!(!token_works(&db, 5, now), "{sees:?} {now}");
            assert!(!session_lives(&db, 1, now), "{sees:?} {now}");
        }
        let _own = entered(enter(&db, "alice", 2, ahead + WEEK));
        assert!(token_works(&db, 5, ahead + WEEK));
    }
}

/// The cleaning reaches every account, whether it is restricted now or later, and takes no login that a small correction of the clock put
/// a minute ahead. The look-ups have the same boundary, and forget the login of their own account only.
#[test]
fn only_logins_that_lie_in_the_future_are_forgotten() {
    let (_dir, db) = db();
    let alice = linked(&db, "alice", Role::User);
    let bob = linked(&db, "bob", Role::User);
    let carol = linked(&db, "carol", Role::User);
    let _done = restrict(&db, "alice");
    let _token = add_token(&db, alice, 5);
    let ids = [alice, bob, carol];
    let stored = |db: &Database| ids.map(|id| seen(db, id));
    let set = |times: [Option<i64>; 3]| {
        for (id, at) in ids.into_iter().zip(times) {
            set_seen(&db, id, at);
        }
    };
    let (kept, future) = (Some(NOW + 60_000), Some(NOW + 60_001));

    set([kept, future, None]);
    assert_eq!(db.forget_future_logins(NOW).unwrap(), 1);
    assert_eq!(stored(&db), [kept, None, None]);
    assert_eq!(db.forget_future_logins(NOW).unwrap(), 0);
    set([future, future, Some(NOW)]);
    assert_eq!(db.forget_future_logins(NOW).unwrap(), 2);
    assert_eq!(stored(&db), [None, None, Some(NOW)]);

    set([kept, future, future]);
    assert!(token_works(&db, 5, NOW));
    assert_eq!(stored(&db), [kept, future, future]);
    set([future, future, future]);
    assert!(!token_works(&db, 5, NOW));
    assert_eq!(stored(&db), [None, future, future]);

    let _own = entered(enter(&db, "alice", 1, NOW));
    set([kept, future, future]);
    assert!(session_lives(&db, 1, NOW));
    assert_eq!(stored(&db), [kept, future, future]);
    set([future, future, future]);
    assert!(!session_lives(&db, 1, NOW));
    assert_eq!(stored(&db), [None, future, future]);

    // A login that is only too old stays: a longer time in the settings can make it count.
    set([Some(NOW - WEEK), None, None]);
    assert!(!token_works(&db, 5, NOW));
    assert_eq!(seen(&db, alice), Some(NOW - WEEK));
}

/// While another program holds the database, a token waits all the same, and the next look-up forgets the login.
#[test]
fn a_token_waits_while_the_login_from_the_future_cannot_be_forgotten() {
    let (dir, db) = db();
    let alice = linked(&db, "alice", Role::User);
    let _done = restrict(&db, "alice");
    let _token = add_token(&db, alice, 5);
    set_seen(&db, alice, Some(NOW + DAY_MS));
    let other = Connection::open(dir.path().join("provider-only.sqlite3")).unwrap();
    other.execute_batch("BEGIN IMMEDIATE").unwrap();
    assert!(!token_works(&db, 5, NOW));
    assert_eq!(seen(&db, alice), Some(NOW + DAY_MS));
    other.execute_batch("ROLLBACK").unwrap();
    assert!(!token_works(&db, 5, NOW));
    assert_eq!(seen(&db, alice), None);
}

/// The days are those of the settings, at once and for everybody; a group that nobody can read says what the defaults say.
#[test]
fn the_days_come_from_the_settings() {
    let (_dir, db) = db();
    let alice = linked(&db, "alice", Role::User);
    let _done = restrict(&db, "alice");
    let _token = add_token(&db, alice, 5);
    let lasts = |days: i64| {
        assert!(token_works(&db, 5, NOW + days * DAY_MS - 1), "{days}");
        assert!(!token_works(&db, 5, NOW + days * DAY_MS), "{days}");
        let access = db.provider_access(alice).unwrap().unwrap();
        assert_eq!(access.until(NOW), Some(NOW + days * DAY_MS));
    };
    lasts(7);
    for set in [1, 90, 30] {
        days(&db, set, false);
        lasts(i64::from(set));
    }
    for broken in ["not json", "{}", r#"{"access_days":30}"#] {
        let _rows = db
            .lock()
            .unwrap()
            .execute(
                "UPDATE resources SET body = ?1 WHERE key = 'provider-only'",
                [broken],
            )
            .unwrap();
        lasts(7);
        assert!(!restricts_new_accounts(&db.lock().unwrap()).unwrap());
    }
}

/// Tokens of a restricted account that never logged in through the provider since that is written down wait at once.
#[test]
fn without_a_login_that_is_written_down_the_tokens_wait() {
    let (_dir, db) = db();
    let alice = linked(&db, "alice", Role::User);
    let _token = add_token(&db, alice, 5);
    let _token = add_token(&db, alice, 6);
    for (seen, waiting) in [
        (None, 2),
        (Some(NOW - WEEK), 2),
        (Some(NOW - WEEK + 1), 0),
        (Some(NOW + 60_001), 2),
    ] {
        set_seen(&db, alice, seen);
        let dry = put_as(&db, "alice", true, None, &ctx(NOW, true));
        let SignInWrite::Written { waiting_tokens, .. } = dry else {
            panic!("it was not written");
        };
        assert_eq!(waiting_tokens, waiting, "{seen:?}");
    }
    set_seen(&db, alice, None);
    let _done = restrict(&db, "alice");
    assert!(!token_works(&db, 5, NOW));
    // An answer to a write that changes nothing says it too.
    let same = put_as(&db, "alice", true, None, &ctx(NOW, false));
    assert!(matches!(
        same,
        SignInWrite::Written {
            waiting_tokens: 2,
            change: Change::Unchanged,
            ..
        }
    ));
    set_seen(&db, alice, Some(NOW));
    let same = put_as(&db, "alice", true, None, &ctx(NOW, false));
    assert!(matches!(
        same,
        SignInWrite::Written {
            waiting_tokens: 0,
            change: Change::Unchanged,
            ..
        }
    ));
}

#[test]
fn lifting_gives_nothing_back_and_wakes_nothing_that_waited() {
    for (later, waited) in [(WEEK - 1, false), (WEEK, true)] {
        let (_dir, db) = db();
        let alice = linked(&db, "alice", Role::User);
        let _done = restrict(&db, "alice");
        let _own = entered(enter(&db, "alice", 1, NOW));
        let _token = add_token(&db, alice, 5);
        let _token = add_token(&db, alice, 6);
        let now = NOW + later;
        let done = lift(&db, "alice", now);
        let SignInWrite::Written {
            removed,
            ended_sessions,
            revoked,
            waiting_tokens,
            continuing_tokens,
            factor_left_to_provider,
            current,
            ..
        } = done
        else {
            panic!("it was not written");
        };
        assert_eq!(removed, RemovedWays::default());
        assert_eq!(continuing_tokens, if waited { 0 } else { 2 }, "{later}");
        assert_eq!((ended_sessions, waiting_tokens), (1, 0));
        assert_eq!(revoked.len(), if waited { 2 } else { 0 }, "{later}");
        assert!(!factor_left_to_provider);
        assert_eq!(current.provider_access, None);
        assert!(!current.has_password);
        assert_eq!(db.provider_access(alice).unwrap(), None);
        let found = db.find_token(&hash(5), now + 400 * DAY_MS).unwrap();
        assert_eq!(found == TokenLookup::Unknown, waited);
        assert_eq!(matches!(found, TokenLookup::Active(_)), !waited);
        assert_eq!(actions(&db, PROVIDER_RESTRICTION_LIFTED), 1);
        assert_eq!(
            number(
                &db,
                "SELECT COUNT(*) FROM sign_in_changes WHERE kind = 'provider_only_off'"
            ),
            1
        );
        // The way back in without the provider: a reset link.
        let link = db.issue_password_reset(&name("alice"), &hash(61), None, now + 9, now);
        assert!(matches!(link, Ok(ResetIssue::Issued(_))));
        let user = db.redeem_password_reset(&hash(61), "new", false, now);
        assert_eq!(user.unwrap().unwrap().id, alice);
        // Lifting twice changes nothing.
        let again = put_as(&db, "alice", false, None, &ctx(now, false));
        assert!(matches!(
            again,
            SignInWrite::Written {
                change: Change::Unchanged,
                waiting_tokens: 0,
                continuing_tokens: 0,
                ..
            }
        ));
        assert_eq!(actions(&db, PROVIDER_RESTRICTION_LIFTED), 1);
    }
}

#[test]
fn who_cannot_be_restricted() {
    let (_dir, db) = db();
    let _root = local(&db, "root", Role::Admin);
    let alice = linked(&db, "alice", Role::User);
    let _bob = local(&db, "bob", Role::User);
    let _bot = db
        .create_user("bot", UserKind::Service, Role::User, None, 1)
        .unwrap();
    let before = sizes(&db);
    let now = ctx(NOW, false);
    let put = |login: &str, own_id| put_as(&db, login, true, own_id, &now);
    assert_eq!(put("nobody", None), SignInWrite::NotFound);
    assert_eq!(put("bot", None), SignInWrite::ServiceAccount);
    assert_eq!(put("bob", None), SignInWrite::NotLinked);
    assert_eq!(put("alice", Some(alice)), SignInWrite::OwnAccount);
    let stale = Preconditions {
        if_match: Some(stuffcloud_core::etag::Condition::parse("\"another\"").unwrap()),
        ..Preconditions::default()
    };
    let spec = AccountSignIn {
        provider_only: true,
    };
    let refused = db.put_account_sign_in(&name("alice"), spec, None, &stale, &now);
    assert_eq!(refused.unwrap(), SignInWrite::PreconditionFailed);
    // Linked with a provider that is not the one of the settings, or there is none.
    configure(&db, OTHER);
    assert_eq!(put("alice", None), SignInWrite::NotLinked);
    configure(&db, ISSUER);
    let deleted = db.delete("settings", "oidc", &Preconditions::default(), &now);
    assert!(deleted.is_ok());
    assert_eq!(put("alice", None), SignInWrite::NotLinked);
    configure(&db, ISSUER);
    let after = sizes(&db);
    assert_eq!(before[..8], after[..8]);
    assert_eq!(db.provider_access(alice).unwrap(), None);
    // Nobody lifts it for themselves either.
    let _done = restrict(&db, "alice");
    let own = put_as(&db, "alice", false, Some(alice), &now);
    assert_eq!(own, SignInWrite::OwnAccount);
    assert!(db.provider_access(alice).unwrap().is_some());
    assert!(matches!(
        put_as(&db, "alice", false, Some(alice + 100), &now),
        SignInWrite::Written { .. }
    ));
}

#[test]
fn the_tag_changes_with_the_restriction_and_is_of_one_account() {
    let (_dir, db) = db();
    let _alice = linked(&db, "alice", Role::User);
    let _bob = linked(&db, "bob", Role::User);
    let tag = |login: &str| sign_in_etag(&db.person(&name(login)).unwrap().unwrap());
    let free = tag("alice");
    assert_ne!(free, tag("bob"));
    let _done = restrict(&db, "alice");
    let bound = tag("alice");
    assert_ne!(free, bound);
    // A login does not get in the way of a write.
    let _own = entered(enter(&db, "alice", 1, NOW + 5));
    assert_eq!(tag("alice"), bound);
    let _done = lift(&db, "alice", NOW);
    assert_eq!(tag("alice"), free);
}

/// An admin can be restricted while another one has a password, is active and is not restricted.
#[test]
fn one_admin_with_a_password_stays() {
    let (_dir, db) = db();
    let _root = linked(&db, "root", Role::Admin);
    let now = ctx(NOW, false);
    let last = |login: &str| put_as(&db, login, true, None, &now) == SignInWrite::LastAdmin;
    assert!(last("root"));
    // Neither is another one: a moderator, a disabled admin, one without a password.
    let _mod = linked(&db, "mod", Role::Moderator);
    let off = linked(&db, "off", Role::Admin);
    let _rows = db
        .lock()
        .unwrap()
        .execute("UPDATE users SET disabled_at = 1 WHERE id = ?1", [off])
        .unwrap();
    let account = ProvidedAccount {
        login: &name("away"),
        email: None,
        with_ticket: false,
    };
    let as_admin = ProviderPerson {
        role: Some(Role::Admin),
        ..person("away")
    };
    let made = db.complete_provider_login(&as_admin, Some(&account), &start(9), &T, NOW);
    let _session = entered(made.unwrap());
    assert!(last("root"));
    // It also holds for an admin who has no password already: otherwise the provider alone would lead to every admin.
    assert!(!last("away"), "root has a password");
    let _done = lift(&db, "away", NOW);
    let _rows = db
        .lock()
        .unwrap()
        .execute("DELETE FROM credentials WHERE kind = 'password'", [])
        .unwrap();
    assert!(last("away"));
    // Somebody who is no admin is not meant.
    assert!(!last("mod"));
    let second = db.create_user("second", UserKind::Person, Role::Admin, None, 1);
    let _ended = db
        .set_password(second.unwrap().id, PASSWORD, None, 1)
        .unwrap();
    assert!(!last("root"));
}

/// Two admins restrict each other, and themselves through the operator, at the same moment: one stays, whoever is first.
#[test]
fn of_two_admins_at_the_same_moment_one_stays() {
    for round in 0..12 {
        let (_dir, db) = db();
        let ids = [
            linked(&db, "alice", Role::Admin),
            linked(&db, "bob", Role::Admin),
        ];
        let barrier = Arc::new(Barrier::new(2));
        let threads: Vec<_> = [("alice", ids[1]), ("bob", ids[0])]
            .into_iter()
            .map(|(login, by)| {
                let (db, barrier) = (Arc::clone(&db), Arc::clone(&barrier));
                let own_id = (round % 2 == 0).then_some(by);
                std::thread::spawn(move || {
                    let _leader = barrier.wait();
                    put_as(&db, login, true, own_id, &ctx(NOW, false))
                })
            })
            .collect();
        let outcomes: Vec<SignInWrite> = threads
            .into_iter()
            .map(|thread| thread.join().unwrap())
            .collect();
        let refused = |outcome: &&SignInWrite| **outcome == SignInWrite::LastAdmin;
        assert_eq!(outcomes.iter().filter(refused).count(), 1);
        assert_eq!(number(&db, "SELECT COUNT(*) FROM credentials"), 1);
    }
}

/// The groups of the provider can take the role of a restricted admin, who is not the one that has to stay, and give it; the last one
/// with a password keeps it.
#[test]
fn roles_from_the_provider_follow_the_same_rule() {
    let (_dir, db) = db();
    let _root = linked(&db, "root", Role::Admin);
    let _alice = linked(&db, "alice", Role::Admin);
    let _done = restrict(&db, "alice");
    let with_role = |subject: &'static str, role: Role, byte: u8| {
        let person = ProviderPerson {
            role: Some(role),
            ..person(subject)
        };
        db.complete_provider_login(&person, None, &start(byte), &T, NOW)
            .unwrap()
    };
    assert!(matches!(
        with_role("root", Role::User, 1),
        ProviderLogin::LastAdmin(_)
    ));
    for (role, byte) in [(Role::User, 2), (Role::Admin, 3)] {
        let session = entered(with_role("alice", role, byte));
        assert_eq!(session.user.role, role);
        let account = db.person(&name("alice")).unwrap().unwrap();
        assert!(account.provider_access.is_some(), "it stays restricted");
    }
    // A new admin through the provider does not make the last one with a password dispensable.
    let root = put_as(&db, "root", true, None, &ctx(NOW, true));
    assert_eq!(root, SignInWrite::LastAdmin);
}

/// The link with the provider is the last way in, so it stays: also from the host, and also when the settings name another provider.
#[test]
fn the_last_link_cannot_be_removed() {
    let (_dir, db) = db();
    let alice = linked(&db, "alice", Role::User);
    let id = db.identities(alice).unwrap()[0].id;
    let unlink = |dry_run: bool| {
        db.unlink_identity(alice, id, &|_| true, None, &ctx(NOW, dry_run))
            .unwrap()
    };
    assert!(matches!(unlink(true), IdentityUnlink::Unlinked(_)));
    let _done = restrict(&db, "alice");
    assert_eq!(unlink(false), IdentityUnlink::LastLogin);
    configure(&db, OTHER);
    assert_eq!(unlink(false), IdentityUnlink::LastLogin);
    // With a link to the new provider the old one can go.
    let _rows = db
        .lock()
        .unwrap()
        .execute(
            "INSERT INTO oidc_identities (user_id, issuer, subject, created_at) VALUES (?1, ?2, 'a', 1)",
            params![alice, OTHER],
        )
        .unwrap();
    assert!(matches!(unlink(false), IdentityUnlink::Unlinked(_)));
    assert!(db.provider_access(alice).unwrap().is_some());
}

/// The provider is gone from the settings, or is another one: nobody restricted logs in, what is open runs to its end, and nothing opens
/// by itself. The same provider again, or the operator, brings the account back.
#[test]
fn without_the_provider_the_account_is_closed_until_somebody_acts() {
    for other in [Some(OTHER), None] {
        let (_dir, db) = db();
        let alice = linked(&db, "alice", Role::User);
        let _done = restrict(&db, "alice");
        let _own = entered(enter(&db, "alice", 1, NOW));
        let _token = add_token(&db, alice, 5);
        if let Some(issuer) = other {
            configure(&db, issuer);
        } else {
            let none = Preconditions::default();
            assert!(
                db.delete("settings", "oidc", &none, &ctx(NOW, false))
                    .is_ok()
            );
        }
        assert_eq!(enter(&db, "alice", 2, NOW), ProviderLogin::Unknown);
        assert!(session_lives(&db, 1, NOW + WEEK - 1));
        assert!(token_works(&db, 5, NOW + WEEK - 1));
        assert!(!token_works(&db, 5, NOW + WEEK) && !session_lives(&db, 1, NOW + WEEK));
        assert!(matches!(
            db.issue_password_reset(&name("alice"), &hash(61), None, NOW + 9, NOW),
            Err(DbError::ProviderOnly)
        ));
        // Lifting asks for no provider.
        let dry = put_as(&db, "alice", false, None, &ctx(NOW, true));
        assert!(matches!(dry, SignInWrite::Written { .. }));
        configure(&db, ISSUER);
        let _own = entered(enter(&db, "alice", 3, NOW + 2 * WEEK));
        assert!(token_works(&db, 5, NOW + 2 * WEEK));
    }
}

/// ADR 0077: an account without a password is not asked for a second factor. The restriction says so, and ends a lock for want of one.
#[test]
fn a_second_factor_is_the_business_of_the_provider() {
    let (_dir, db) = db();
    let _root = local(&db, "root", Role::Admin);
    let alice = linked(&db, "alice", Role::User);
    let _bob = linked(&db, "bob", Role::User);
    let left = |write: &SignInWrite| match write {
        SignInWrite::Written {
            factor_left_to_provider,
            ..
        } => *factor_left_to_provider,
        _refused => panic!("it was not written"),
    };
    let free = put_as(&db, "bob", true, None, &ctx(NOW, true));
    assert!(!left(&free));
    write_group(
        &db,
        "second-factor",
        r#"{"required_for":"everybody","deadline_days":1}"#,
    );
    let hold = || hold_of(&db.lock().unwrap(), alice).unwrap();
    assert_eq!(hold(), Hold::SettingUp);
    let done = restrict(&db, "alice");
    assert!(left(&done));
    assert_eq!(hold(), Hold::None);
    let own = entered(enter(&db, "alice", 1, NOW));
    assert_eq!(own.hold, Hold::None);
    // Lifted, and with a password again, it is asked as before.
    let lifted = lift(&db, "alice", NOW);
    assert!(!left(&lifted));
    let _ended = db.set_password(alice, PASSWORD, None, NOW).unwrap();
    assert_eq!(hold(), Hold::SettingUp);
}

/// `new_accounts`: an account that the first login makes belongs to the provider from the start, and only such a one.
#[test]
fn new_accounts_can_belong_to_the_provider_from_the_start() {
    for wanted in [false, true] {
        let (_dir, db) = db();
        let old = linked(&db, "old", Role::User);
        days(&db, 3, wanted);
        let account = ProvidedAccount {
            login: &name("alice"),
            email: None,
            with_ticket: false,
        };
        let made = db.complete_provider_login(&person("s-1"), Some(&account), &start(1), &T, NOW);
        let session = entered(made.unwrap());
        let alice = session.user.id;
        let access = db.provider_access(alice).unwrap();
        assert_eq!(
            access,
            wanted.then_some(ProviderAccess {
                since: NOW,
                vouched_at: Some(NOW),
                lasts: 3 * DAY_MS
            })
        );
        assert!(session_lives(&db, 1, NOW));
        let rows: Vec<_> = db
            .audit_log()
            .unwrap()
            .into_iter()
            .filter(|row| row.action == RESTRICTED_TO_PROVIDER)
            .map(|row| (row.actor, row.key))
            .collect();
        let row = (Some(format!("user:{alice}/provider")), alice.to_string());
        assert_eq!(rows, if wanted { vec![row] } else { Vec::new() });
        assert_eq!(db.set_password(alice, PASSWORD, None, NOW).is_err(), wanted);
        // One that is there stays as it is.
        let _own = entered(enter(&db, "old", 2, NOW));
        assert_eq!(db.provider_access(old).unwrap(), None);
    }
}

/// What the migration takes over: the last login with any link, and nobody is restricted.
#[test]
fn the_migration_takes_the_last_login_over() {
    let mut conn = Connection::open_in_memory().unwrap();
    let old = &crate::migrate::MIGRATIONS[..37];
    assert_eq!(crate::migrate::migrate(&mut conn, old).unwrap().version, 37);
    conn.execute_batch(
        "INSERT INTO users (id, login, kind, role, created_at, updated_at)
         VALUES (1, 'alice', 'person', 'user', 1, 1), (2, 'bob', 'person', 'user', 1, 1),
                (3, 'carol', 'person', 'user', 1, 1), (4, 'bot', 'service', 'user', 1, 1);
         INSERT INTO oidc_identities (user_id, issuer, subject, created_at, last_login_at)
         VALUES (1, 'https://a.example.com', 'a', 1, 20), (1, 'https://b.example.com', 'a', 1, 30),
                (2, 'https://a.example.com', 'b', 1, NULL);",
    )
    .unwrap();
    let report = crate::migrate::migrate(&mut conn, crate::migrate::MIGRATIONS).unwrap();
    assert!(report.applied.contains(&38));
    let rows: Vec<(Option<i64>, Option<i64>)> = conn
        .prepare("SELECT provider_only_since, provider_seen_at FROM users ORDER BY id")
        .unwrap()
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(
        rows,
        [(None, Some(30)), (None, None), (None, None), (None, None)]
    );
    // A service account has no login that could be restricted.
    let service = conn.execute("UPDATE users SET provider_only_since = 1 WHERE id = 4", []);
    assert!(service.is_err());
    let person = conn.execute("UPDATE users SET provider_only_since = 1 WHERE id = 1", []);
    assert_eq!(person.unwrap(), 1);
}

/// What happens next to the accounts.
#[derive(Debug, Clone, Copy)]
enum Step {
    Restrict(usize, bool),
    Enter(usize),
    SetPassword(usize),
    Link(usize),
    AddApp(usize),
    Clean,
    Clock(i64),
}

/// The byte of the token of an account.
fn token_of(who: usize) -> u8 {
    200_u8.saturating_add(u8::try_from(who).unwrap())
}

fn step() -> impl Strategy<Value = Step> {
    prop_oneof![
        4 => (0..3_usize, any::<bool>()).prop_map(|(who, on)| Step::Restrict(who, on)),
        3 => (0..3_usize).prop_map(Step::Enter),
        2 => (0..3_usize).prop_map(Step::SetPassword),
        2 => (0..3_usize).prop_map(Step::Link),
        1 => (0..3_usize).prop_map(Step::AddApp),
        1 => Just(Step::Clean),
        3 => prop_oneof![0..9 * DAY_MS, -9 * DAY_MS..0].prop_map(Step::Clock),
    ]
}

crate::tests::database_proptest! {
    #![cases(48)]

    /// Whatever is tried in whatever order, with a clock that jumps: a restricted account has no other way in, an admin with a password
    /// stays, and a session or a token of it works only within the days after a login through the provider. A login that was seen while it
    /// lay in the future never counts again.
    #[test]
    fn the_rules_hold_in_every_order(steps in proptest::collection::vec(step(), 1..24)) {
        let (_dir, db) = db();
        let names = ["root", "alice", "bob"];
        let ids = [
            linked(&db, "root", Role::Admin),
            linked(&db, "alice", Role::Admin),
            linked(&db, "bob", Role::User),
        ];
        let mut now = NOW;
        let mut vouched = [Some(NOW); 3];
        for (index, id) in ids.iter().enumerate() {
            let _token = add_token(&db, *id, token_of(index));
        }
        for (round, step) in steps.into_iter().enumerate() {
            let byte = u8::try_from(round).unwrap();
            match step {
                Step::Restrict(who, on) => {
                    let _outcome = put_as(&db, names[who], on, None, &ctx(now, false));
                }
                Step::Enter(who) => {
                    let _own = entered(enter(&db, names[who], byte, now));
                    vouched[who] = Some(now);
                    prop_assert!(session_lives(&db, byte, now));
                }
                Step::SetPassword(who) => {
                    let _outcome = db.set_password(ids[who], PASSWORD, None, now);
                }
                Step::Link(who) => {
                    let _outcome =
                        db.issue_password_reset(&name(names[who]), &hash(byte), None, now.saturating_add(9), now);
                }
                Step::AddApp(who) => {
                    let _outcome = db.begin_totp(ids[who], &Secret::from_bytes(SECRET), None, now);
                }
                Step::Clean => {
                    let ahead = vouched.map(|at| at.filter(|at| *at > now.saturating_add(60_000)));
                    let forgotten = db.forget_future_logins(now).unwrap();
                    prop_assert_eq!(forgotten, ahead.iter().flatten().count());
                    vouched = std::array::from_fn(|who| vouched[who].filter(|_at| ahead[who].is_none()));
                }
                Step::Clock(by) => now = now.saturating_add(by),
            }
            let others = number(
                &db,
                "SELECT (SELECT COUNT(*) FROM credentials c JOIN users u ON u.id = c.user_id
                         WHERE u.provider_only_since IS NOT NULL)
                      + (SELECT COUNT(*) FROM password_resets p JOIN users u ON u.id = p.user_id
                         WHERE u.provider_only_since IS NOT NULL)",
            );
            prop_assert_eq!(others, 0);
            let admins = number(
                &db,
                "SELECT COUNT(*) FROM users u JOIN credentials c ON c.user_id = u.id
                 WHERE u.role = 'admin' AND c.kind = 'password'",
            );
            prop_assert!(admins >= 1);
            for who in 0..3 {
                let access = db.provider_access(ids[who]).unwrap();
                let restricted = access.is_some();
                if let Some(access) = access {
                    prop_assert_eq!(access.vouched_at, vouched[who]);
                }
                let within = vouched[who]
                    .is_some_and(|at| (-60_000..WEEK).contains(&now.saturating_sub(at)));
                match db.find_token(&hash(token_of(who)), now).unwrap() {
                    TokenLookup::Active(_) => prop_assert!(!restricted || within),
                    TokenLookup::Waiting(_) => {
                        prop_assert!(restricted && !within);
                        vouched[who] = vouched[who].filter(|at| *at <= now.saturating_add(60_000));
                    }
                    // Revoked by lifting the restriction while it waited.
                    TokenLookup::Unknown => {}
                    TokenLookup::Expired => prop_assert!(false, "it has no end"),
                }
            }
        }
    }
}
