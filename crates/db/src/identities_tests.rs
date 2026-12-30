//! Tests of [`crate::identities`].

use std::sync::{Arc, Barrier};

use proptest::prelude::*;
use stuffcloud_core::account::Identifier;
use stuffcloud_core::passkey::{PasskeyId, PasskeyName};
use stuffcloud_core::second_factor::STEP_UP_MS;
use stuffcloud_core::session::{SignedInWith, UserKind};
use stuffcloud_core::token::Token;

use super::*;
use crate::{
    ActingSession, Credential, CredentialKind, MailedReset, NewPasskey, PasskeyRemoval,
    Preconditions, SessionLookup, TokenHash, token_hash,
};

const T: Timeouts = Timeouts {
    idle_ms: 100_000_000,
    absolute_ms: 1_000_000_000,
};
const NOW: i64 = 1_763_510_400_000;
const ISSUER: &str = "https://id.example.com/app/";
const OTHER: &str = "https://login.example.org";
const HOST: &str = "app.example.com";

/// A database whose settings name `issuer`.
fn db_with(issuer: Option<&str>) -> (tempfile::TempDir, Arc<Database>) {
    let dir = tempfile::tempdir().unwrap();
    let db = Database::open(&dir.path().join("identities.sqlite3")).unwrap();
    let _ = db.migrate().unwrap();
    if let Some(issuer) = issuer {
        configure(&db, issuer);
    }
    (dir, Arc::new(db))
}

fn db() -> (tempfile::TempDir, Arc<Database>) {
    db_with(Some(ISSUER))
}

fn configure(db: &Database, issuer: &str) {
    let body = format!(r#"{{"name":"Login","issuer":"{issuer}"}}"#);
    let _ = db
        .put(
            "settings",
            "oidc",
            &body,
            &Preconditions::default(),
            &ctx(None),
        )
        .unwrap();
}

fn ctx(actor: Option<&str>) -> WriteContext {
    WriteContext {
        now: NOW,
        actor: actor.map(str::to_owned),
        dry_run: false,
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

fn start(byte: u8) -> SessionStart {
    SessionStart {
        tokens: rotation(byte),
        replaces: None,
        max_per_user: Some(10),
    }
}

fn login(name: &str) -> Login {
    Login::parse(name).unwrap()
}

const fn person(subject: &str) -> ProviderPerson<'_> {
    ProviderPerson {
        issuer: ISSUER,
        subject,
        role: None,
        proven_at: None,
    }
}

const fn with_role(subject: &str, role: Role) -> ProviderPerson<'_> {
    ProviderPerson {
        role: Some(role),
        ..person(subject)
    }
}

/// An account with a password.
fn local(db: &Database, name: &str, role: Role) -> i64 {
    let id = db
        .create_user(name, UserKind::Person, role, None, 1)
        .unwrap()
        .id;
    let _ = db.set_password(id, "a stored hash", None, 1).unwrap();
    id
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

fn alive(db: &Database, byte: u8) -> bool {
    matches!(
        db.find_session(&hash(byte), &T, NOW).unwrap(),
        SessionLookup::Active(_)
    )
}

/// Links `subject` to an account with a session of its own.
fn link(db: &Database, user_id: i64, subject: &str, byte: u8) -> Identity {
    let session = session(db, user_id, byte);
    match db
        .link_identity(user_id, &person(subject), session.id, &rotation(byte), NOW)
        .unwrap()
    {
        IdentityLink::Linked(identity) => identity,
        other => panic!("{other:?}"),
    }
}

fn complete(db: &Database, person: &ProviderPerson<'_>, byte: u8) -> ProviderLogin {
    db.complete_provider_login(person, None, &start(byte), &T, NOW)
        .unwrap()
}

fn logged_in(outcome: ProviderLogin) -> Session {
    match outcome {
        ProviderLogin::LoggedIn { session, .. } => session,
        other => panic!("{other:?}"),
    }
}

/// The security rows of the log, oldest first: actor, action and object.
fn rows(db: &Database) -> Vec<(String, String, String)> {
    db.audit_log()
        .unwrap()
        .into_iter()
        .filter(|row| row.category == "security")
        .map(|row| {
            (
                row.actor.unwrap_or_default(),
                row.action,
                format!("{}:{}", row.kind, row.key),
            )
        })
        .collect()
}

fn actions(db: &Database) -> Vec<String> {
    rows(db).into_iter().map(|(_, action, _)| action).collect()
}

fn role_of(db: &Database, name: &str) -> Role {
    db.person(&login(name)).unwrap().unwrap().user.role
}

fn everything(db: &Database) -> (usize, usize, usize) {
    let conn = db.lock().unwrap();
    let count = |table: &str| {
        let count: i64 = conn
            .query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |row| {
                row.get(0)
            })
            .unwrap();
        usize::try_from(count).unwrap()
    };
    (count("users"), count("sessions"), count("audit_log"))
}

#[test]
fn a_login_through_the_provider_is_named_so_in_the_list_of_sessions() {
    let (_dir, db) = db();
    let account = ProvidedAccount {
        login: &login("alice"),
        email: None,
        with_ticket: false,
    };
    let first = db.complete_provider_login(&person("s-1"), Some(&account), &start(1), &T, NOW);
    let user = logged_in(first.unwrap()).user.id;
    // Once for the login that makes the account and once for the one after it.
    let _second = logged_in(complete(&db, &person("s-1"), 2));
    let ways: Vec<_> = db.sessions_of(user, &T, NOW).unwrap();
    let ways: Vec<_> = ways.iter().map(|entry| entry.signed_in_with).collect();
    assert_eq!(ways, [Some(SignedInWith::Provider); 2]);
}

#[test]
fn a_first_login_makes_an_account_without_a_password() {
    let (_dir, db) = db();
    let email = Email::parse("alice@example.com").unwrap();
    let account = ProvidedAccount {
        login: &login("alice"),
        email: Some(&email),
        with_ticket: false,
    };
    let first = logged_in(
        db.complete_provider_login(&person("s-1"), Some(&account), &start(1), &T, NOW)
            .unwrap(),
    );
    assert_eq!(first.user.login, "alice");
    assert_eq!(first.user.role, Role::User);
    assert_eq!(first.user.kind, UserKind::Person);
    assert_eq!(first.csrf_hash, hash(101));
    let profile = db.profile(first.user.id).unwrap().unwrap();
    assert_eq!(profile.email.as_deref(), Some("alice@example.com"));
    assert!(!profile.has_password);
    let who = format!("user:{}", first.user.id);
    let identity = db.identities(first.user.id).unwrap().pop().unwrap();
    let object = format!("identity:{}", identity.id);
    let row = |action: &str, object: &str| (who.clone(), action.to_owned(), object.to_owned());
    assert_eq!(
        rows(&db),
        [
            row("user.created", &who),
            row("identity.linked", &object),
            row("identity.login", &object),
            row("session.created", &format!("session:{}", first.id)),
        ]
    );
    assert_eq!((identity.issuer.as_str(), identity.usable), (ISSUER, true));
    assert_eq!(identity.user_id, first.user.id);
    assert_eq!(
        (identity.created_at, identity.last_login_at),
        (NOW, Some(NOW))
    );

    // The second login finds the account, whatever name would be proposed now.
    let account = ProvidedAccount {
        login: &login("somebody"),
        email: None,
        with_ticket: false,
    };
    let second = logged_in(
        db.complete_provider_login(&person("s-1"), Some(&account), &start(2), &T, NOW)
            .unwrap(),
    );
    assert_eq!(second.user, first.user);
    assert!(alive(&db, 1) && alive(&db, 2));
}

#[test]
fn nobody_gets_an_account_by_its_name_or_address() {
    let (_dir, db) = db();
    let alice = local(&db, "alice", Role::Admin);
    let _ = db
        .lock()
        .unwrap()
        .execute(
            "UPDATE users SET email = 'alice@example.com' WHERE id = ?1",
            [alice],
        )
        .unwrap();
    let before = everything(&db);
    let email = Email::parse("alice@example.com").unwrap();
    let create = |name: &str, byte: u8| {
        let account = ProvidedAccount {
            login: &login(name),
            email: Some(&email),
            with_ticket: false,
        };
        db.complete_provider_login(&person("s-1"), Some(&account), &start(byte), &T, NOW)
            .unwrap()
    };
    assert_eq!(create("alice", 1), ProviderLogin::LoginTaken);
    assert_eq!(everything(&db), before);
    assert_eq!(complete(&db, &person("s-1"), 1), ProviderLogin::Unknown);
    assert_eq!(everything(&db), before);
    // With a name of their own they get an account of their own, without the address.
    let other = logged_in(create("alice2", 1));
    assert_ne!(other.user.id, alice);
    assert_eq!(db.profile(other.user.id).unwrap().unwrap().email, None);
    assert_eq!(db.identities(alice).unwrap(), []);
}

#[test]
fn an_identity_of_another_issuer_opens_nothing() {
    let (_dir, db) = db();
    let alice = local(&db, "alice", Role::User);
    let identity = link(&db, alice, "s-1", 1);
    assert!(identity.usable);
    let elsewhere = ProviderPerson {
        issuer: OTHER,
        ..person("s-1")
    };
    let account = ProvidedAccount {
        login: &login("mallory"),
        email: None,
        with_ticket: false,
    };
    let attempt = |person: &ProviderPerson<'_>| {
        db.complete_provider_login(person, Some(&account), &start(9), &T, NOW)
            .unwrap()
    };
    assert_eq!(attempt(&elsewhere), ProviderLogin::Unknown);

    // The settings change: the old identity stays, but it is no way in, not for a login on its way either.
    configure(&db, OTHER);
    let left = db.identities(alice).unwrap();
    assert_eq!((left.len(), left[0].usable), (1, false));
    assert_eq!(attempt(&person("s-1")), ProviderLogin::Unknown);
    // The same subject at the new issuer is somebody else.
    let stranger = logged_in(attempt(&elsewhere));
    assert_ne!(stranger.user.id, alice);
    let step_up = |who: (&str, &str)| {
        db.step_up_with_identity(alice, 1, who, NOW, &rotation(1), NOW)
            .unwrap()
    };
    assert_eq!(step_up((ISSUER, "s-1")), IdentityStepUp::NotLinked);
    assert_eq!(step_up((OTHER, "s-1")), IdentityStepUp::NotLinked);
    // Alice links again, and both are listed.
    let at_new = ProviderPerson {
        issuer: OTHER,
        ..person("s-2")
    };
    let own = session(&db, alice, 3);
    assert!(matches!(
        db.link_identity(alice, &at_new, own.id, &rotation(4), NOW)
            .unwrap(),
        IdentityLink::Linked(Identity { usable: true, .. })
    ));
    let usable: Vec<bool> = db
        .identities(alice)
        .unwrap()
        .iter()
        .map(|identity| identity.usable)
        .collect();
    assert_eq!(usable, [false, true]);
}

#[test]
fn without_settings_nothing_works() {
    let (_dir, db) = db_with(None);
    let alice = local(&db, "alice", Role::User);
    let own = session(&db, alice, 1);
    assert_eq!(complete(&db, &person("s-1"), 2), ProviderLogin::Unknown);
    assert_eq!(
        db.link_identity(alice, &person("s-1"), own.id, &rotation(3), NOW)
            .unwrap(),
        IdentityLink::NotConfigured
    );
    assert!(alive(&db, 1));
    assert_eq!(db.identities(alice).unwrap(), []);
}

#[test]
fn a_disabled_account_stays_out() {
    let (_dir, db) = db();
    let _admin = local(&db, "root", Role::Admin);
    let alice = local(&db, "alice", Role::User);
    let _identity = link(&db, alice, "s-1", 1);
    disable(&db, "alice");
    let before = everything(&db);
    // Not even its role changes.
    assert_eq!(
        complete(&db, &with_role("s-1", Role::Admin), 2),
        ProviderLogin::Disabled(alice)
    );
    assert_eq!(everything(&db), before);
    assert_eq!(role_of(&db, "alice"), Role::User);
}

fn disable(db: &Database, name: &str) {
    use stuffcloud_core::admin_account::{AccountState, AdminAccountSpec};
    let role = role_of(db, name);
    let spec = AdminAccountSpec {
        role,
        state: AccountState::Disabled,
    };
    let _ = db
        .put_person(
            &login(name),
            spec,
            None,
            &Preconditions::default(),
            &ctx(None),
        )
        .unwrap();
}

/// A login that takes the role away takes the right to host with it (#525).
#[test]
fn the_groups_take_the_right_to_host_too() {
    let (_dir, db) = db();
    let _root = local(&db, "root", Role::Admin);
    let alice = local(&db, "alice", Role::Admin);
    let _linked = link(&db, alice, "s-1", 1);
    db.lock()
        .unwrap()
        .execute_batch(&format!(
            "INSERT INTO zones (id, dns_name, enabled, hosting_roles, accounts_only, anonymous_hosting,
                                public_sites, interstitial, managed, created_at, updated_at)
             VALUES (1, 'example.org', 1, 'admin', 0, 0, 1, 1, 0, 1, 1);
             INSERT INTO sites (id, zone_id, name, chosen, owner_id, visibility, state, first_published_at, created_at,
                                updated_at)
             VALUES (7, 1, 'garden', 0, {alice}, 'internal', 'published', 1, 1, 1);"
        ))
        .unwrap();
    let loss = |db: &Database| {
        let site = db.site_by_id(7, crate::Whose::Everybody).unwrap().unwrap();
        site.hosting_lost.map(|loss| loss.cause)
    };
    let _session = logged_in(complete(&db, &with_role("s-1", Role::Admin), 2));
    assert_eq!(loss(&db), None);
    let _session = logged_in(complete(&db, &with_role("s-1", Role::User), 3));
    assert_eq!(
        loss(&db),
        Some(stuffcloud_core::hosting_period::LossCause::Role)
    );
    let _session = logged_in(complete(&db, &with_role("s-1", Role::Admin), 4));
    assert_eq!(loss(&db), None);
}

#[test]
fn the_groups_set_the_role_before_the_session_starts() {
    let (_dir, db) = db();
    let _root = local(&db, "root", Role::Admin);
    let account = ProvidedAccount {
        login: &login("alice"),
        email: None,
        with_ticket: false,
    };
    let first = logged_in(
        db.complete_provider_login(
            &with_role("s-1", Role::Admin),
            Some(&account),
            &start(1),
            &T,
            NOW,
        )
        .unwrap(),
    );
    assert_eq!(first.user.role, Role::Admin);
    assert_eq!(role_of(&db, "alice"), Role::Admin);
    let by_provider = format!("user:{}/provider", first.user.id);
    assert_eq!(provider_actor(first.user.id), by_provider);
    let role_rows = |db: &Database| {
        rows(db)
            .into_iter()
            .filter(|(_, action, _)| action == "user.role_changed")
            .map(|(actor, _, _)| actor)
            .collect::<Vec<_>>()
    };
    assert_eq!(role_rows(&db), std::slice::from_ref(&by_provider));
    // The same role again changes nothing: the first session lives.
    let _second = logged_in(complete(&db, &with_role("s-1", Role::Admin), 2));
    assert!(alive(&db, 1));
    // Without a mapping the role stays.
    let third = logged_in(complete(&db, &person("s-1"), 3));
    assert_eq!(third.user.role, Role::Admin);
    assert_eq!(role_rows(&db).len(), 1);
    // Out of the group: every session from before ends, the new one is a user's.
    let fourth = logged_in(complete(&db, &with_role("s-1", Role::User), 4));
    assert_eq!(fourth.user.role, Role::User);
    assert_eq!(
        [1, 2, 3, 4].map(|byte| alive(&db, byte)),
        [false, false, false, true]
    );
    assert_eq!(role_rows(&db), [by_provider.clone(), by_provider]);
    // She was an admin, so only the host gives her a reset link (ADR 0037).
    let details = db.person(&login("alice")).unwrap().unwrap();
    assert_eq!(details.admin_until, Some(NOW));
}

#[test]
fn a_demotion_names_the_service_accounts_to_look_at() {
    let (_dir, db) = db();
    let _root = local(&db, "root", Role::Admin);
    let alice = local(&db, "alice", Role::Admin);
    let _bot = db
        .create_user("bot", UserKind::Service, Role::Admin, None, 1)
        .unwrap();
    let _identity = link(&db, alice, "s-1", 1);
    let named = |role: Role, byte: u8| match complete(&db, &with_role("s-1", role), byte) {
        ProviderLogin::LoggedIn {
            service_accounts_to_check,
            ..
        } => service_accounts_to_check,
        other => panic!("{other:?}"),
    };
    assert_eq!(named(Role::Admin, 2), [""; 0]);
    assert_eq!(named(Role::User, 3), ["bot"]);
    assert_eq!(named(Role::User, 4), [""; 0]);
    assert_eq!(named(Role::Admin, 5), [""; 0]);
}

#[test]
fn the_last_usable_admin_keeps_the_role_and_is_refused() {
    let (_dir, db) = db();
    let alice = local(&db, "alice", Role::Admin);
    let _identity = link(&db, alice, "s-1", 1);
    let before = everything(&db);
    let demoted = with_role("s-1", Role::User);
    assert_eq!(complete(&db, &demoted, 2), ProviderLogin::LastAdmin(alice));
    assert_eq!(everything(&db), before);
    assert_eq!(role_of(&db, "alice"), Role::Admin);
    assert!(alive(&db, 1));
    // An admin without a password is none that gets in when the provider is down.
    let account = ProvidedAccount {
        login: &login("bob"),
        email: None,
        with_ticket: false,
    };
    let bob = logged_in(
        db.complete_provider_login(
            &with_role("s-2", Role::Admin),
            Some(&account),
            &start(3),
            &T,
            NOW,
        )
        .unwrap(),
    );
    assert_eq!(complete(&db, &demoted, 4), ProviderLogin::LastAdmin(alice));
    // Bob himself was never one that counts, so he can go.
    let as_user = logged_in(complete(&db, &with_role("s-2", Role::User), 5));
    assert_eq!(
        (as_user.user.id, as_user.user.role),
        (bob.user.id, Role::User)
    );
    // With another usable admin, so can Alice.
    let _root = local(&db, "root", Role::Admin);
    assert_eq!(logged_in(complete(&db, &demoted, 6)).user.role, Role::User);
}

/// The settings ask admins, or everybody, for a second factor, and every account but `root` has used up its time for that.
fn out_of_time(db: &Database, required_for: &str) {
    let body = format!(r#"{{"required_for":"{required_for}","deadline_days":1}}"#);
    let _ = db
        .put(
            "settings",
            "second-factor",
            &body,
            &Preconditions::default(),
            &ctx(None),
        )
        .unwrap();
    let conn = db.lock().unwrap();
    let _rows = conn
        .execute(
            "INSERT INTO factor_times (user_id, length_ms, used_ms, stopped_from)
             SELECT id, 86400000, 86400000, 0 FROM users WHERE kind = 'person' AND login <> 'root'",
            [],
        )
        .unwrap();
}

/// The role is settled first: whoever the provider makes a user is not locked for what is asked of admins.
#[test]
fn a_demotion_at_the_provider_counts_before_the_lock() {
    let (_dir, db) = db();
    let _root = local(&db, "root", Role::Admin);
    let alice = local(&db, "alice", Role::Admin);
    let _bot = db
        .create_user("bot", UserKind::Service, Role::Admin, None, 1)
        .unwrap();
    let _identity = link(&db, alice, "s-1", 1);
    out_of_time(&db, "administrators");
    assert!(matches!(
        complete(&db, &person("s-1"), 2),
        ProviderLogin::FactorOverdue { .. }
    ));
    let user = logged_in(complete(&db, &with_role("s-1", Role::User), 3));
    assert_eq!(user.user.role, Role::User);
    assert_eq!(user.hold, Hold::None);
}

/// Where the lock stays, the demotion is written all the same, and so is the refusal.
#[test]
fn a_refused_login_still_takes_the_role_away() {
    let (_dir, db) = db();
    let _root = local(&db, "root", Role::Admin);
    let alice = local(&db, "alice", Role::Admin);
    let _identity = link(&db, alice, "s-1", 1);
    out_of_time(&db, "everybody");
    let _bot = db
        .create_user("bot", UserKind::Service, Role::Admin, None, 1)
        .unwrap();
    assert_eq!(
        complete(&db, &with_role("s-1", Role::User), 2),
        ProviderLogin::FactorOverdue {
            user_id: alice,
            service_accounts_to_check: vec!["bot".to_owned()],
        }
    );
    assert_eq!(role_of(&db, "alice"), Role::User);
    let said = actions(&db);
    for action in ["user.role_changed", LOGIN_FACTOR_OVERDUE] {
        assert_eq!(said.iter().filter(|one| *one == action).count(), 1);
    }
    assert!(!said.contains(&"identity.login".to_owned()));
    assert!(!alive(&db, 1) && !alive(&db, 2));
}

/// Somebody who becomes an admin again by the provider, with nothing left of the time: refused, with a trace.
#[test]
fn a_promotion_at_the_provider_can_end_in_the_lock() {
    let (_dir, db) = db();
    let _root = local(&db, "root", Role::Admin);
    let alice = local(&db, "alice", Role::User);
    let _identity = link(&db, alice, "s-1", 1);
    out_of_time(&db, "administrators");
    let outcome =
        db.complete_provider_login(&with_role("s-1", Role::Admin), None, &start(2), &T, NOW);
    assert!(matches!(outcome, Ok(ProviderLogin::FactorOverdue { .. })));
    assert_eq!(role_of(&db, "alice"), Role::Admin);
    let said = actions(&db);
    for action in ["user.role_changed", LOGIN_FACTOR_OVERDUE] {
        assert_eq!(said.iter().filter(|one| *one == action).count(), 1);
    }
    let details = db.person(&login("alice")).unwrap().unwrap();
    assert!(details.factor_deadline.unwrap().locked);
}

/// Whoever is no usable admin loses nothing the instance needs, also when there is no usable admin at all.
#[test]
fn an_admin_without_a_password_is_demoted_like_anybody() {
    let (_dir, db) = db();
    let account = ProvidedAccount {
        login: &login("bob"),
        email: None,
        with_ticket: false,
    };
    let first = db.complete_provider_login(
        &with_role("s-2", Role::Admin),
        Some(&account),
        &start(1),
        &T,
        NOW,
    );
    assert_eq!(logged_in(first.unwrap()).user.role, Role::Admin);
    let demoted = logged_in(complete(&db, &with_role("s-2", Role::User), 2));
    assert_eq!(demoted.user.role, Role::User);
    // Nor does a change between the two lower roles take one.
    let carol = local(&db, "carol", Role::User);
    let _identity = link(&db, carol, "s-3", 3);
    let raised = logged_in(complete(&db, &with_role("s-3", Role::Moderator), 4));
    assert_eq!(raised.user.role, Role::Moderator);
}

#[test]
fn a_login_is_as_fresh_as_the_proof_at_the_provider() {
    let (_dir, db) = db();
    let alice = local(&db, "alice", Role::User);
    let _identity = link(&db, alice, "s-1", 1);
    for (byte, proven_at, mark) in [
        (2, None, NO_PROOF),
        (3, Some(NOW - STEP_UP_MS), NOW - STEP_UP_MS),
        (4, Some(NOW - 1), NOW - 1),
        // Its clock runs ahead.
        (5, Some(NOW + 30_000), NOW),
    ] {
        let login = ProviderPerson {
            proven_at,
            ..person("s-1")
        };
        let session = logged_in(complete(&db, &login, byte));
        assert_eq!(session.stepped_up_at, Some(mark));
        let SessionLookup::Active(stored) = db.find_session(&hash(byte), &T, NOW).unwrap() else {
            panic!("the session is gone")
        };
        assert_eq!(stored, session);
    }
}

#[test]
fn a_login_replaces_the_session_of_the_request_and_keeps_the_cap() {
    let (_dir, db) = db();
    let alice = local(&db, "alice", Role::User);
    let _identity = link(&db, alice, "s-1", 1);
    let old = session(&db, alice, 2);
    let start = SessionStart {
        replaces: Some(PresentedSession {
            id: old.id,
            token_hash: old.token_hash,
        }),
        max_per_user: Some(1),
        ..start(3)
    };
    let _new = logged_in(
        db.complete_provider_login(&person("s-1"), None, &start, &T, NOW)
            .unwrap(),
    );
    assert_eq!([1, 2, 3].map(|byte| alive(&db, byte)), [false, false, true]);
    assert!(actions(&db).contains(&"session.replaced".to_owned()));
    assert!(actions(&db).contains(&"session.evicted".to_owned()));
}

#[test]
fn linking_ends_the_other_sessions_and_is_told() {
    let (_dir, db) = db();
    let alice = local(&db, "alice", Role::User);
    let own = session(&db, alice, 1);
    let _other = session(&db, alice, 2);
    let IdentityLink::Linked(identity) = db
        .link_identity(alice, &person("s-1"), own.id, &rotation(3), NOW)
        .unwrap()
    else {
        panic!("not linked")
    };
    assert_eq!([1, 2, 3].map(|byte| alive(&db, byte)), [false, false, true]);
    assert_eq!(db.identities(alice).unwrap(), [identity]);
    assert_eq!(told(&db, alice), [SignInChange::ProviderLinked]);
    assert!(actions(&db).contains(&"identity.linked".to_owned()));
}

fn told(db: &Database, user_id: i64) -> Vec<SignInChange> {
    db.sign_in_changes(user_id)
        .unwrap()
        .into_iter()
        .map(|change| change.kind)
        .filter(|kind| *kind != SignInChange::PasswordChanged)
        .collect()
}

#[test]
fn a_person_belongs_to_one_account_and_an_account_has_one_of_an_issuer() {
    let (_dir, db) = db();
    let alice = local(&db, "alice", Role::User);
    let bob = local(&db, "bob", Role::User);
    let _identity = link(&db, alice, "s-1", 1);
    let of_bob = session(&db, bob, 2);
    let of_alice = session(&db, alice, 3);
    let before = everything(&db);
    let attempt = |user_id: i64, subject: &str, session: i64| {
        db.link_identity(user_id, &person(subject), session, &rotation(4), NOW)
            .unwrap()
    };
    assert_eq!(attempt(bob, "s-1", of_bob.id), IdentityLink::Taken);
    assert_eq!(
        attempt(alice, "s-1", of_alice.id),
        IdentityLink::AlreadyLinked
    );
    assert_eq!(
        attempt(alice, "s-2", of_alice.id),
        IdentityLink::AlreadyLinked
    );
    // The session is gone by now.
    assert_eq!(attempt(bob, "s-2", 999), IdentityLink::NoSession);
    assert_eq!(everything(&db), before);
    assert_eq!(db.identities(bob).unwrap(), []);
    // The table itself holds both rules.
    let conn = db.lock().unwrap();
    for (user, subject) in [(bob, "s-1"), (alice, "s-2")] {
        assert!(
            conn.execute(
                "INSERT INTO oidc_identities (user_id, issuer, subject, created_at)
                 VALUES (?1, ?2, ?3, 1)",
                params![user, ISSUER, subject],
            )
            .is_err()
        );
    }
}

fn unlink(db: &Database, user_id: i64, id: i64, keep: Option<(i64, Rotation)>) -> IdentityUnlink {
    db.unlink_identity(user_id, id, &at_host, keep, &ctx(Some("user:9/session")))
        .unwrap()
}

fn at_host(passkey: &crate::Passkey) -> bool {
    passkey.rp_id == HOST
}

fn passkey(db: &Database, user_id: i64, byte: u8, host: &str) {
    let own = session(db, user_id, byte);
    let new = NewPasskey {
        user_id,
        public_id: PasskeyId::from_bytes([byte; 16]),
        credential_id: vec![byte; 16],
        public_key: vec![byte],
        user_handle: vec![7; 64],
        rp_id: host.to_owned(),
        name: PasskeyName::parse("Phone").unwrap(),
        sign_count: 0,
        backup_eligible: true,
        backed_up: false,
        transports: Vec::new(),
    };
    let _ = db
        .add_passkey(&new, &[], own.id, &rotation(byte), NOW)
        .unwrap();
}

#[test]
fn unlinking_ends_the_other_sessions_and_is_told() {
    let (_dir, db) = db();
    let alice = local(&db, "alice", Role::User);
    let bob = local(&db, "bob", Role::User);
    let identity = link(&db, alice, "s-1", 1);
    let own = session(&db, alice, 2);
    assert_eq!(unlink(&db, bob, identity.id, None), IdentityUnlink::Unknown);
    assert_eq!(
        unlink(&db, alice, identity.id + 1, None),
        IdentityUnlink::Unknown
    );
    let dry = WriteContext {
        dry_run: true,
        ..ctx(None)
    };
    let before = everything(&db);
    assert_eq!(
        db.unlink_identity(alice, identity.id, &at_host, None, &dry)
            .unwrap(),
        IdentityUnlink::Unlinked(identity.clone())
    );
    assert_eq!(
        unlink(&db, alice, identity.id, Some((999, rotation(3)))),
        IdentityUnlink::NoSession
    );
    assert_eq!(everything(&db), before);
    assert_eq!(
        unlink(&db, alice, identity.id, Some((own.id, rotation(3)))),
        IdentityUnlink::Unlinked(identity.clone())
    );
    assert_eq!([1, 2, 3].map(|byte| alive(&db, byte)), [false, false, true]);
    assert_eq!(db.identities(alice).unwrap(), []);
    assert_eq!(
        told(&db, alice),
        [SignInChange::ProviderUnlinked, SignInChange::ProviderLinked]
    );
    assert!(rows(&db).contains(&(
        "user:9/session".to_owned(),
        "identity.unlinked".to_owned(),
        format!("identity:{}", identity.id)
    )));
    assert_eq!(complete(&db, &person("s-1"), 4), ProviderLogin::Unknown);
}

/// An account that only the provider lets in.
fn provided(db: &Database, name: &str, subject: &str, byte: u8) -> i64 {
    let account = ProvidedAccount {
        login: &login(name),
        email: None,
        with_ticket: false,
    };
    let outcome = db
        .complete_provider_login(&person(subject), Some(&account), &start(byte), &T, NOW)
        .unwrap();
    logged_in(outcome).user.id
}

#[test]
fn the_last_way_in_stays() {
    let (_dir, db) = db();
    let alice = provided(&db, "alice", "s-1", 1);
    let id = db.identities(alice).unwrap()[0].id;
    assert_eq!(unlink(&db, alice, id, None), IdentityUnlink::LastLogin);
    // A passkey of another address does not count, one of this address does.
    passkey(&db, alice, 2, "old.example.com");
    assert_eq!(unlink(&db, alice, id, None), IdentityUnlink::LastLogin);
    passkey(&db, alice, 3, HOST);
    let remove = |byte: u8| {
        db.delete_passkey(
            alice,
            PasskeyId::from_bytes([byte; 16]),
            &at_host,
            &Preconditions::default(),
            None,
            &ctx(None),
        )
        .unwrap()
    };
    // With the provider, the usable passkey is not the last way in. Without it, it is.
    configure(&db, OTHER);
    assert_eq!(remove(3), PasskeyRemoval::LastLogin);
    let expected = stored(&db, alice, 2);
    assert_eq!(
        remove(2),
        PasskeyRemoval::Deleted {
            previous: Box::new(expected)
        }
    );
    configure(&db, ISSUER);
    let expected = stored(&db, alice, 3);
    assert_eq!(
        remove(3),
        PasskeyRemoval::Deleted {
            previous: Box::new(expected)
        }
    );
    assert_eq!(unlink(&db, alice, id, None), IdentityUnlink::LastLogin);
    // An identity of the issuer from before is no way in either.
    configure(&db, OTHER);
    assert_eq!(unlink(&db, alice, id, None), IdentityUnlink::LastLogin);
    // With a password it goes.
    let _ = db.set_password(alice, "a stored hash", None, NOW).unwrap();
    assert!(matches!(
        unlink(&db, alice, id, None),
        IdentityUnlink::Unlinked(Identity { usable: false, .. })
    ));
}

/// What a write of the group `oidc` with this issuer (`None`: its deletion) says about lost logins.
fn lost(db: &Database, issuer: Option<&str>, dry_run: bool) -> Option<LostLogins> {
    let ctx = WriteContext {
        dry_run,
        ..ctx(None)
    };
    let any = Preconditions::default();
    if let Some(issuer) = issuer {
        let body = format!(r#"{{"name":"Another","issuer":"{issuer}"}}"#);
        let answer = db.put("settings", "oidc", &body, &any, &ctx).unwrap();
        let crate::PutOutcome::Written(written) = answer else {
            panic!("the group is not written");
        };
        written.lost_logins
    } else {
        let answer = db.delete("settings", "oidc", &any, &ctx).unwrap();
        let crate::DeleteOutcome::Deleted { lost_logins, .. } = answer else {
            panic!("the group is not deleted");
        };
        lost_logins
    }
}

#[test]
fn a_new_issuer_says_who_loses_the_login() {
    let (_dir, db) = db();
    assert_eq!(lost(&db, Some(OTHER), true), None, "nobody is linked");
    // One with nothing else, one with a password, one with a passkey, and one who is not linked.
    let _alice = provided(&db, "alice", "s-1", 1);
    let bob = local(&db, "bob", Role::User);
    let _linked = link(&db, bob, "s-2", 2);
    let carol = provided(&db, "carol", "s-3", 3);
    passkey(&db, carol, 4, HOST);
    let dave = local(&db, "dave", Role::User);
    let all = Some(LostLogins {
        accounts: 3,
        without_other_login: 1,
    });
    assert_eq!(lost(&db, Some(OTHER), true), all);
    assert_eq!(lost(&db, None, true), all);
    // The same issuer costs nobody anything, and another resource is no provider.
    assert_eq!(lost(&db, Some(ISSUER), true), None);
    let old = format!(r#"{{"issuer":"{ISSUER}"}}"#);
    for resource in [("settings", "signup"), ("zone", "oidc")] {
        let conn = db.lock().unwrap();
        assert_eq!(
            lost_logins(&conn, resource, Some(&old), None).unwrap(),
            None
        );
    }
    // The real write says it too. Then the links of the old issuer are lost already.
    assert_eq!(lost(&db, Some(OTHER), false), all);
    assert_eq!(lost(&db, None, true), None);
    // Whoever is linked with both goes on; whoever has the new one only is not counted either.
    let other = |subject| ProviderPerson {
        issuer: OTHER,
        ..person(subject)
    };
    for (id, subject, byte) in [(bob, "o-2", 5), (dave, "o-4", 6)] {
        let own = session(&db, id, byte);
        let linked = db.link_identity(id, &other(subject), own.id, &rotation(byte), NOW);
        assert!(matches!(linked.unwrap(), IdentityLink::Linked(_)));
    }
    configure(&db, ISSUER);
    assert_eq!(
        lost(&db, Some(OTHER), true),
        Some(LostLogins {
            accounts: 2,
            without_other_login: 1
        })
    );
    assert_eq!(lost(&db, None, false), all);
    // Without a document before there is nothing to lose, also with one that cannot be read.
    assert_eq!(lost(&db, Some(OTHER), false), None);
    let conn = db.lock().unwrap();
    for before in [None, Some("{"), Some("{}")] {
        assert_eq!(
            lost_logins(&conn, ("settings", "oidc"), before, None).unwrap(),
            None
        );
    }
}

fn stored(db: &Database, user_id: i64, byte: u8) -> crate::Passkey {
    db.passkey(user_id, PasskeyId::from_bytes([byte; 16]))
        .unwrap()
        .unwrap()
}

#[test]
fn a_step_up_needs_the_person_of_the_account() {
    let (_dir, db) = db();
    let alice = local(&db, "alice", Role::User);
    let bob = local(&db, "bob", Role::User);
    let _of_alice = link(&db, alice, "s-1", 1);
    let _of_bob = link(&db, bob, "s-2", 2);
    let own = session(&db, alice, 3);
    let before = everything(&db);
    let step_up = |user_id: i64, session: i64, subject: &str, proven_at: i64| {
        db.step_up_with_identity(
            user_id,
            session,
            (ISSUER, subject),
            proven_at,
            &rotation(4),
            NOW,
        )
        .unwrap()
    };
    for subject in ["s-2", "s-3", ""] {
        assert_eq!(
            step_up(alice, own.id, subject, NOW),
            IdentityStepUp::NotLinked,
            "{subject}"
        );
    }
    // A session of somebody else, and one that is gone.
    assert_eq!(step_up(bob, own.id, "s-2", NOW), IdentityStepUp::NoSession);
    assert_eq!(step_up(alice, 999, "s-1", NOW), IdentityStepUp::NoSession);
    assert_eq!(everything(&db), before);
    assert!(alive(&db, 3));
    assert_eq!(
        step_up(alice, own.id, "s-1", NOW - 5),
        IdentityStepUp::Accepted
    );
    assert!(!alive(&db, 3));
    let mark = |byte: u8| match db.find_session(&hash(byte), &T, NOW).unwrap() {
        SessionLookup::Active(session) => session.stepped_up_at,
        other => panic!("{other:?}"),
    };
    assert_eq!(mark(4), Some(NOW - 5));
    assert_eq!(
        step_up(alice, own.id, "s-1", NOW + 5),
        IdentityStepUp::Accepted
    );
    assert_eq!(mark(4), Some(NOW));
    assert_eq!(
        actions(&db)
            .iter()
            .filter(|action| *action == "identity.step_up")
            .count(),
        2
    );
}

#[test]
fn writes_of_a_session_that_ended_do_nothing() {
    let (_dir, db) = db();
    let alice = local(&db, "alice", Role::User);
    let own = session(&db, alice, 1);
    let identity = link(&db, alice, "s-1", 2);
    // The link ended the session `own`.
    let caller = db.acting_as(
        Credential::Session(ActingSession {
            id: own.id,
            token_hash: own.token_hash,
            expires_at: NOW + 1000,
            held: Hold::None,
        }),
        NOW,
    );
    let ended = |error: DbError| {
        assert!(matches!(
            error,
            DbError::CredentialEnded(CredentialKind::Session)
        ));
    };
    ended(
        caller
            .link_identity(alice, &person("s-2"), own.id, &rotation(3), NOW)
            .unwrap_err(),
    );
    ended(
        caller
            .unlink_identity(alice, identity.id, &at_host, None, &ctx(None))
            .unwrap_err(),
    );
    ended(
        caller
            .step_up_with_identity(alice, own.id, (ISSUER, "s-1"), NOW, &rotation(3), NOW)
            .unwrap_err(),
    );
    assert_eq!(db.identities(alice).unwrap(), [identity]);
}

#[test]
fn two_first_logins_at_once_make_one_account() {
    let (_dir, db) = db();
    let barrier = Arc::new(Barrier::new(2));
    let threads: Vec<_> = [1_u8, 2]
        .into_iter()
        .map(|byte| {
            let (db, barrier) = (Arc::clone(&db), Arc::clone(&barrier));
            std::thread::spawn(move || {
                let _leader = barrier.wait();
                provided(&db, "alice", "s-1", byte)
            })
        })
        .collect();
    let ids: Vec<i64> = threads
        .into_iter()
        .map(|thread| thread.join().unwrap())
        .collect();
    assert_eq!(ids[0], ids[1]);
    assert!(alive(&db, 1) && alive(&db, 2));
}

/// #448: a ticket holds what the provider said some minutes ago. Once the person has an account it opens
/// nothing and changes no role, whatever name was chosen.
#[test]
fn a_ticket_never_sets_the_role_of_an_account_that_is_there() {
    let (_dir, db) = db();
    let _root = local(&db, "root", Role::Admin);
    let choose = |name: &str, with_ticket: bool, person: &ProviderPerson<'_>, byte: u8| {
        let account = ProvidedAccount {
            login: &login(name),
            email: None,
            with_ticket,
        };
        db.complete_provider_login(person, Some(&account), &start(byte), &T, NOW)
            .unwrap()
    };
    let as_admin = with_role("s-1", Role::Admin);
    let first = logged_in(choose("alice", true, &as_admin, 1));
    assert_eq!(first.user.role, Role::Admin);
    // The group is gone, and so is the role.
    let lowered = logged_in(complete(&db, &with_role("s-1", Role::User), 2));
    assert_eq!(lowered.user.role, Role::User);
    let before = everything(&db);
    for name in ["alice-2", "alice", "root"] {
        assert_eq!(
            choose(name, true, &as_admin, 3),
            ProviderLogin::AlreadyLinked
        );
    }
    assert_eq!(everything(&db), before);
    assert_eq!(role_of(&db, "alice"), Role::User);
    // An answer that was just checked does set it.
    let raised = logged_in(choose("alice-2", false, &as_admin, 4));
    assert_eq!(
        (raised.user.id, raised.user.role),
        (first.user.id, Role::Admin)
    );
}

/// #448: the audit log names a link by its number, so the number of a removed one is not given again.
#[test]
fn the_number_of_a_removed_link_does_not_come_back() {
    let (_dir, db) = db();
    let alice = local(&db, "alice", Role::User);
    let first = link(&db, alice, "s-1", 1);
    assert!(matches!(
        unlink(&db, alice, first.id, None),
        IdentityUnlink::Unlinked(_)
    ));
    let bob = local(&db, "bob", Role::User);
    assert_eq!(link(&db, bob, "s-2", 2).id, first.id + 1);
}

#[test]
fn an_account_without_a_password_gets_no_link_by_mail() {
    let (_dir, db) = db();
    let email = Email::parse("alice@example.com").unwrap();
    let account = ProvidedAccount {
        login: &login("alice"),
        email: Some(&email),
        with_ticket: false,
    };
    let outcome = db
        .complete_provider_login(&person("s-1"), Some(&account), &start(1), &T, NOW)
        .unwrap();
    let alice = logged_in(outcome).user.id;
    let ask = |token: u8| {
        db.issue_password_reset_for_mail(
            &Identifier::Login(login("alice")),
            &hash(token),
            NOW + 1000,
            NOW,
            0,
        )
        .unwrap()
    };
    assert_eq!(ask(5), MailedReset::NoPassword);
    let _ = db.set_password(alice, "a stored hash", None, NOW).unwrap();
    assert!(matches!(ask(6), MailedReset::Issued { .. }));
}

#[test]
fn debug_output_names_nobody() {
    let (_dir, db) = db();
    let alice = local(&db, "alice", Role::User);
    let identity = link(&db, alice, "the-subject", 1);
    assert_eq!(
        format!("{identity:?}"),
        "Identity { id: 1, user_id: 1, usable: true, .. }"
    );
    assert_eq!(
        format!("{:?}", with_role("the-subject", Role::Admin)),
        "ProviderPerson { role: Some(Admin), .. }"
    );
}

crate::tests::database_proptest! {
    #![cases(24)]

    /// Whatever the groups say, whoever logs in: a usable admin stays, a session has the role the
    /// provider gave, and a refused login changed nothing.
    #[test]
    fn a_usable_admin_always_stays(
        logins in prop::collection::vec((0_usize..3, any::<Option<bool>>()), 1..12)
    ) {
        let (_dir, db) = db();
        let names = ["root", "alice", "bob"];
        for (index, name) in names.iter().enumerate() {
            let role = if index < 2 { Role::Admin } else { Role::User };
            let id = local(&db, name, role);
            let _identity = link(&db, id, name, u8::try_from(index).unwrap());
        }
        for (step, (who, admin)) in logins.into_iter().enumerate() {
            let name = names[who];
            let role = admin.map(|admin| if admin { Role::Admin } else { Role::User });
            let before = role_of(&db, name);
            let login = ProviderPerson { role, ..person(name) };
            match complete(&db, &login, u8::try_from(step).unwrap().saturating_add(10)) {
                ProviderLogin::LoggedIn { session, .. } => {
                    prop_assert_eq!(session.user.role, role.unwrap_or(before));
                }
                ProviderLogin::LastAdmin(_) => prop_assert_eq!(role_of(&db, name), before),
                _ => prop_assert!(false, "every login is known and active"),
            }
            let admins = names.iter().filter(|name| role_of(&db, name) == Role::Admin).count();
            prop_assert!(admins > 0);
        }
    }
}
