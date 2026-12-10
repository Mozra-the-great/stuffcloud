//! Tests of [`crate::tokens`].

use stuffcloud_core::account::Login;
use stuffcloud_core::etag::Condition;
use stuffcloud_core::scope::Scopes;
use stuffcloud_core::session::{Role, UserKind};
use stuffcloud_core::token::Token;

use super::*;
use crate::store::BootstrapOutcome;
use crate::{AuditEntry, token_hash};

const NOW: i64 = 1_800_000_000_000;

fn db() -> (tempfile::TempDir, Database) {
    let dir = tempfile::tempdir().unwrap();
    let db = Database::open(&dir.path().join("tokens.sqlite3")).unwrap();
    let _ = db.migrate().unwrap();
    (dir, db)
}

fn person(db: &Database, login: &str, role: Role) -> User {
    db.create_user(login, UserKind::Person, role, None, 1)
        .unwrap()
}

fn secret(byte: u8) -> IssuedSecret {
    IssuedSecret {
        hash: token_hash(&Token::from_bytes([byte; 32])),
        prefix: format!("sct_{byte:02x}{byte:02x}{byte:02x}{byte:02x}"),
    }
}

fn fields(scopes: &[&str], expires_at: Option<i64>) -> TokenFields {
    TokenFields {
        scopes: Scopes::parse(scopes.iter().copied()).unwrap(),
        expires_at,
    }
}

fn ctx(now: i64, dry_run: bool) -> WriteContext {
    WriteContext {
        now,
        actor: Some("user:1".to_owned()),
        dry_run,
    }
}

fn if_match(tag: &str) -> Preconditions {
    Preconditions {
        if_match: Some(Condition::parse(&format!("\"{tag}\"")).unwrap()),
        if_none_match: None,
    }
}

fn create_only() -> Preconditions {
    Preconditions {
        if_match: None,
        if_none_match: Some(Condition::Any),
    }
}

fn written(outcome: TokenWrite) -> (Change, Option<ApiToken>, ApiToken) {
    match outcome {
        TokenWrite::Written(written) => (written.change, written.previous, written.current),
        other => panic!("{other:?}"),
    }
}

fn put(
    db: &Database,
    owner: &User,
    name: &str,
    with: &TokenFields,
    byte: u8,
    now: i64,
) -> (Change, Option<ApiToken>, ApiToken) {
    written(
        db.put_token(
            owner.id,
            name,
            with,
            &secret(byte),
            &Preconditions::default(),
            &ctx(now, false),
        )
        .unwrap(),
    )
}

fn security(db: &Database) -> Vec<(Option<String>, String, String, String)> {
    db.audit_log()
        .unwrap()
        .into_iter()
        .filter(|entry| entry.category == "security" && entry.kind != "user")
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

fn row(actor: Option<&str>, action: &str, key: i64) -> (Option<String>, String, String, String) {
    (
        actor.map(str::to_owned),
        action.to_owned(),
        TOKEN_KIND.to_owned(),
        key.to_string(),
    )
}

#[test]
fn a_token_is_created_once_then_changed_idempotently() {
    let (_dir, db) = db();
    let alice = person(&db, "alice", Role::User);
    let first = fields(&["tokens:read", "sites:write"], None);
    let (change, previous, created) = put(&db, &alice, "ci", &first, 1, NOW);
    assert_eq!(change, Change::Created);
    assert_eq!(previous, None);
    assert_eq!(created.owner, alice);
    assert_eq!(created.name, "ci");
    assert_eq!(created.prefix, "sct_01010101");
    assert_eq!(created.scopes, first.scopes);
    assert_eq!(created.expires_at, None);
    assert_eq!(
        (created.created_at, created.updated_at, created.last_used_at),
        (NOW, NOW, None)
    );
    assert_eq!(
        db.token(alice.id, "ci", NOW).unwrap(),
        Some(created.clone())
    );
    // The same fields again: nothing changes, not even a timestamp, and the secret given is
    // not used.
    let (change, previous, current) = put(&db, &alice, "ci", &first, 2, NOW + 5);
    assert_eq!(change, Change::Unchanged);
    assert_eq!(previous.as_ref(), Some(&created));
    assert_eq!(current, created);
    assert_eq!(
        db.find_token(&secret(2).hash, NOW + 5).unwrap(),
        TokenLookup::Unknown
    );
    // Other fields: updated, the secret stays.
    let second = fields(&["sites:read"], Some(NOW + 1000));
    let (change, previous, current) = put(&db, &alice, "ci", &second, 3, NOW + 10);
    assert_eq!(change, Change::Updated);
    assert_eq!(previous, Some(created.clone()));
    assert_eq!(current.scopes, second.scopes);
    assert_eq!(current.expires_at, Some(NOW + 1000));
    assert_eq!(current.updated_at, NOW + 10);
    assert_eq!(current.created_at, NOW);
    assert_eq!(current.prefix, "sct_01010101");
    assert_ne!(current.etag(), created.etag());
    assert_eq!(db.token(alice.id, "ci", NOW + 10).unwrap(), Some(current));
    assert!(matches!(
        db.find_token(&secret(1).hash, NOW + 10).unwrap(),
        TokenLookup::Active(_)
    ));
    assert_eq!(
        security(&db),
        [
            row(Some("user:1"), "token.created", created.id),
            row(Some("user:1"), "token.updated", created.id),
        ]
    );
}

#[test]
fn names_are_per_owner() {
    let (_dir, db) = db();
    let alice = person(&db, "alice", Role::User);
    let bob = person(&db, "bob", Role::Admin);
    let read = fields(&["sites:read"], None);
    let (_, _, of_alice) = put(&db, &alice, "ci", &read, 1, NOW);
    let (change, _, of_bob) = put(&db, &bob, "ci", &read, 2, NOW);
    assert_eq!(change, Change::Created);
    assert_ne!(of_alice.id, of_bob.id);
    // The same scopes of another owner have another entity tag.
    assert_ne!(of_alice.etag(), of_bob.etag());
    assert_eq!(
        db.tokens_of(alice.id, NOW).unwrap(),
        std::slice::from_ref(&of_alice)
    );
    assert_eq!(
        db.tokens_of(bob.id, NOW).unwrap(),
        std::slice::from_ref(&of_bob)
    );
    let (_, _, deploy) = put(&db, &alice, "deploy", &read, 3, NOW);
    assert_eq!(
        db.all_tokens(NOW).unwrap(),
        [of_alice.clone(), deploy.clone(), of_bob]
    );
    assert_eq!(db.tokens_of(alice.id, NOW).unwrap(), [of_alice, deploy]);
    assert_eq!(db.token(alice.id, "nope", NOW).unwrap(), None);
}

#[test]
fn a_secret_hash_is_unique() {
    let (_dir, db) = db();
    let alice = person(&db, "alice", Role::User);
    let _ = put(&db, &alice, "one", &fields(&[], None), 1, NOW);
    let error = db
        .put_token(
            alice.id,
            "two",
            &fields(&[], None),
            &secret(1),
            &Preconditions::default(),
            &ctx(NOW, false),
        )
        .unwrap_err();
    assert!(matches!(error, DbError::Sqlite(_)), "{error:?}");
    assert_eq!(db.tokens_of(alice.id, NOW).unwrap().len(), 1);
}

#[test]
fn a_dry_run_changes_nothing() {
    let (_dir, db) = db();
    let alice = person(&db, "alice", Role::User);
    let read = fields(&["sites:read"], None);
    let (change, _, would) = written(
        db.put_token(
            alice.id,
            "ci",
            &read,
            &secret(1),
            &Preconditions::default(),
            &ctx(NOW, true),
        )
        .unwrap(),
    );
    assert_eq!(change, Change::Created);
    assert_eq!(would.scopes, read.scopes);
    assert_eq!(db.token(alice.id, "ci", NOW).unwrap(), None);
    assert_eq!(
        db.find_token(&secret(1).hash, NOW).unwrap(),
        TokenLookup::Unknown
    );
    let (_, _, created) = put(&db, &alice, "ci", &read, 1, NOW);
    let wider = fields(&["sites:write"], None);
    let (change, _, _) = written(
        db.put_token(
            alice.id,
            "ci",
            &wider,
            &secret(9),
            &Preconditions::default(),
            &ctx(NOW + 1, true),
        )
        .unwrap(),
    );
    assert_eq!(change, Change::Updated);
    assert_eq!(
        db.token(alice.id, "ci", NOW + 1).unwrap(),
        Some(created.clone())
    );
    let rotated = db
        .rotate_token(
            alice.id,
            "ci",
            &secret(2),
            &Preconditions::default(),
            &ctx(NOW + 2, true),
        )
        .unwrap();
    assert!(matches!(rotated, TokenRotate::Rotated(_)));
    assert_eq!(
        db.token(alice.id, "ci", NOW + 2).unwrap(),
        Some(created.clone())
    );
    let revoked = db
        .revoke_token(
            alice.id,
            "ci",
            &Preconditions::default(),
            &ctx(NOW + 3, true),
        )
        .unwrap();
    assert_eq!(revoked, TokenRevoke::Revoked(created.clone()));
    assert_eq!(
        db.token(alice.id, "ci", NOW + 3).unwrap(),
        Some(created.clone())
    );
    assert!(matches!(
        db.find_token(&secret(1).hash, NOW + 3).unwrap(),
        TokenLookup::Active(_)
    ));
    // Only the real create is in the audit log.
    assert_eq!(
        security(&db),
        [row(Some("user:1"), "token.created", created.id)]
    );
}

#[test]
fn preconditions_guard_every_write() {
    let (_dir, db) = db();
    let alice = person(&db, "alice", Role::User);
    let read = fields(&["sites:read"], None);
    // Create-only on a new name works, on an existing one it fails.
    let (change, _, created) = written(
        db.put_token(
            alice.id,
            "ci",
            &read,
            &secret(1),
            &create_only(),
            &ctx(NOW, false),
        )
        .unwrap(),
    );
    assert_eq!(change, Change::Created);
    assert_eq!(
        db.put_token(
            alice.id,
            "ci",
            &read,
            &secret(2),
            &create_only(),
            &ctx(NOW, false)
        )
        .unwrap(),
        TokenWrite::PreconditionFailed
    );
    let stale = if_match("00000000000000000000000000000000");
    let fresh = if_match(&created.etag());
    let write = fields(&["sites:write"], None);
    assert_eq!(
        db.put_token(alice.id, "ci", &write, &secret(2), &stale, &ctx(NOW, false))
            .unwrap(),
        TokenWrite::PreconditionFailed
    );
    assert_eq!(
        db.rotate_token(alice.id, "ci", &secret(2), &stale, &ctx(NOW, false))
            .unwrap(),
        TokenRotate::PreconditionFailed
    );
    assert_eq!(
        db.revoke_token(alice.id, "ci", &stale, &ctx(NOW, false))
            .unwrap(),
        TokenRevoke::PreconditionFailed
    );
    // If-Match on a token that does not exist fails too.
    assert_eq!(
        db.put_token(
            alice.id,
            "new",
            &write,
            &secret(3),
            &fresh,
            &ctx(NOW, false)
        )
        .unwrap(),
        TokenWrite::PreconditionFailed
    );
    assert_eq!(
        db.token(alice.id, "ci", NOW).unwrap(),
        Some(created.clone())
    );
    // The right tag: the write goes ahead; a rotation keeps the tag.
    let (change, _, updated) = written(
        db.put_token(
            alice.id,
            "ci",
            &write,
            &secret(2),
            &fresh,
            &ctx(NOW + 1, false),
        )
        .unwrap(),
    );
    assert_eq!(change, Change::Updated);
    let tag = if_match(&updated.etag());
    let TokenRotate::Rotated(rotated) = db
        .rotate_token(alice.id, "ci", &secret(4), &tag, &ctx(NOW + 2, false))
        .unwrap()
    else {
        panic!("not rotated")
    };
    assert_eq!(rotated.etag(), updated.etag());
    assert_eq!(
        db.revoke_token(alice.id, "ci", &tag, &ctx(NOW + 3, false))
            .unwrap(),
        TokenRevoke::Revoked(rotated)
    );
}

#[test]
fn a_rotation_kills_the_old_secret() {
    let (_dir, db) = db();
    let alice = person(&db, "alice", Role::User);
    let (_, _, created) = put(&db, &alice, "ci", &fields(&["sites:read"], None), 1, NOW);
    assert!(matches!(
        db.find_token(&secret(1).hash, NOW + TOUCH_INTERVAL_MS)
            .unwrap(),
        TokenLookup::Active(_)
    ));
    let rotated = db
        .rotate_token(
            alice.id,
            "ci",
            &secret(2),
            &Preconditions::default(),
            &ctx(NOW + 2 * TOUCH_INTERVAL_MS, false),
        )
        .unwrap();
    let TokenRotate::Rotated(rotated) = rotated else {
        panic!("{rotated:?}")
    };
    assert_eq!(rotated.prefix, "sct_02020202");
    assert_eq!(rotated.last_used_at, None);
    assert_eq!(rotated.updated_at, NOW + 2 * TOUCH_INTERVAL_MS);
    assert_eq!(rotated.created_at, NOW);
    assert_eq!(rotated.id, created.id);
    let now = NOW + 2 * TOUCH_INTERVAL_MS;
    assert_eq!(
        db.find_token(&secret(1).hash, now).unwrap(),
        TokenLookup::Unknown
    );
    assert!(matches!(
        db.find_token(&secret(2).hash, now).unwrap(),
        TokenLookup::Active(_)
    ));
    assert_eq!(
        db.token(alice.id, "ci", now).unwrap().unwrap().prefix,
        "sct_02020202"
    );
    assert_eq!(
        db.rotate_token(
            alice.id,
            "nope",
            &secret(3),
            &Preconditions::default(),
            &ctx(now, false)
        )
        .unwrap(),
        TokenRotate::NotFound
    );
    assert_eq!(
        security(&db),
        [
            row(Some("user:1"), "token.created", created.id),
            row(Some("user:1"), "token.rotated", created.id),
        ]
    );
}

#[test]
fn a_revoked_token_is_refused_at_once() {
    let (_dir, db) = db();
    let alice = person(&db, "alice", Role::User);
    let (_, _, created) = put(&db, &alice, "ci", &fields(&["sites:read"], None), 1, NOW);
    assert!(matches!(
        db.find_token(&secret(1).hash, NOW).unwrap(),
        TokenLookup::Active(_)
    ));
    assert_eq!(
        db.revoke_token(
            alice.id,
            "ci",
            &Preconditions::default(),
            &ctx(NOW + 1, false)
        )
        .unwrap(),
        TokenRevoke::Revoked(ApiToken {
            last_used_at: Some(NOW),
            ..created.clone()
        })
    );
    assert_eq!(
        db.find_token(&secret(1).hash, NOW + 1).unwrap(),
        TokenLookup::Unknown
    );
    assert_eq!(
        db.revoke_token(
            alice.id,
            "ci",
            &Preconditions::default(),
            &ctx(NOW + 2, false)
        )
        .unwrap(),
        TokenRevoke::NotFound
    );
    // The name is free again; a new token gets a new secret.
    let (change, _, again) = put(
        &db,
        &alice,
        "ci",
        &fields(&["sites:read"], None),
        2,
        NOW + 3,
    );
    assert_eq!(change, Change::Created);
    assert_ne!(again.id, created.id);
    assert_eq!(
        security(&db),
        [
            row(Some("user:1"), "token.created", created.id),
            row(Some("user:1"), "token.revoked", created.id),
            row(Some("user:1"), "token.created", again.id),
        ]
    );
}

#[test]
fn an_expired_token_is_gone_everywhere() {
    let (_dir, db) = db();
    let alice = person(&db, "alice", Role::User);
    let short = fields(&["sites:read"], Some(NOW + 100));
    let (_, _, created) = put(&db, &alice, "ci", &short, 1, NOW);
    assert!(matches!(
        db.find_token(&secret(1).hash, NOW + 99).unwrap(),
        TokenLookup::Active(_)
    ));
    // From the exact millisecond of its expiry on.
    assert_eq!(
        db.find_token(&secret(1).hash, NOW + 100).unwrap(),
        TokenLookup::Expired
    );
    assert_eq!(db.token(alice.id, "ci", NOW + 100).unwrap(), None);
    assert_eq!(
        db.token(alice.id, "ci", NOW + 99).unwrap(),
        Some(ApiToken {
            last_used_at: Some(NOW + 99),
            ..created.clone()
        })
    );
    assert!(db.tokens_of(alice.id, NOW + 100).unwrap().is_empty());
    assert!(db.all_tokens(NOW + 100).unwrap().is_empty());
    assert_eq!(db.tokens_of(alice.id, NOW + 99).unwrap().len(), 1);
    assert_eq!(db.all_tokens(NOW + 99).unwrap().len(), 1);
    // Rotating or revoking it finds nothing; a dry run leaves the row for the purge.
    assert_eq!(
        db.rotate_token(
            alice.id,
            "ci",
            &secret(2),
            &Preconditions::default(),
            &ctx(NOW + 200, true)
        )
        .unwrap(),
        TokenRotate::NotFound
    );
    assert_eq!(
        db.find_token(&secret(1).hash, NOW + 200).unwrap(),
        TokenLookup::Expired
    );
    assert_eq!(
        db.revoke_token(
            alice.id,
            "ci",
            &Preconditions::default(),
            &ctx(NOW + 200, false)
        )
        .unwrap(),
        TokenRevoke::NotFound
    );
    assert_eq!(
        db.find_token(&secret(1).hash, NOW + 200).unwrap(),
        TokenLookup::Unknown
    );
    // A PUT of an expired name makes a new token with the new secret, never the old one back.
    let (_, _, again) = put(&db, &alice, "again", &short, 3, NOW);
    let (change, previous, renewed) = put(
        &db,
        &alice,
        "again",
        &fields(&["sites:read"], Some(NOW + 10_000)),
        4,
        NOW + 500,
    );
    assert_eq!(change, Change::Created);
    assert_eq!(previous, None);
    assert_ne!(renewed.id, again.id);
    assert_eq!(
        db.find_token(&secret(3).hash, NOW + 500).unwrap(),
        TokenLookup::Unknown
    );
    assert!(matches!(
        db.find_token(&secret(4).hash, NOW + 500).unwrap(),
        TokenLookup::Active(_)
    ));
    assert_eq!(
        security(&db),
        [
            row(Some("user:1"), "token.created", created.id),
            row(None, "token.expired", created.id),
            row(Some("user:1"), "token.created", again.id),
            row(None, "token.expired", again.id),
            row(Some("user:1"), "token.created", renewed.id),
        ]
    );
}

#[test]
fn expired_tokens_are_purged() {
    let (_dir, db) = db();
    let alice = person(&db, "alice", Role::User);
    let (_, _, short) = put(&db, &alice, "short", &fields(&[], Some(NOW + 10)), 1, NOW);
    let (_, _, later) = put(&db, &alice, "later", &fields(&[], Some(NOW + 20)), 2, NOW);
    let (_, _, never) = put(&db, &alice, "never", &fields(&[], None), 3, NOW);
    assert_eq!(db.purge_expired_api_tokens(NOW + 9).unwrap(), 0);
    assert_eq!(db.purge_expired_api_tokens(NOW + 10).unwrap(), 1);
    assert_eq!(db.purge_expired_api_tokens(NOW + 10).unwrap(), 0);
    assert_eq!(db.purge_expired_api_tokens(i64::MAX).unwrap(), 1);
    assert_eq!(
        db.tokens_of(alice.id, i64::MAX).unwrap(),
        std::slice::from_ref(&never)
    );
    assert_eq!(
        security(&db),
        [
            row(Some("user:1"), "token.created", short.id),
            row(Some("user:1"), "token.created", later.id),
            row(Some("user:1"), "token.created", never.id),
            row(None, "token.expired", short.id),
            row(None, "token.expired", later.id),
        ]
    );
}

#[test]
fn the_last_use_is_written_at_most_once_a_minute() {
    let (_dir, db) = db();
    let alice = person(&db, "alice", Role::User);
    let _ = put(&db, &alice, "ci", &fields(&["sites:read"], None), 1, NOW);
    let used = |now: i64| match db.find_token(&secret(1).hash, now).unwrap() {
        TokenLookup::Active(token) => token.last_used_at,
        other => panic!("{other:?}"),
    };
    assert_eq!(used(NOW + 1), Some(NOW + 1));
    assert_eq!(used(NOW + 2), Some(NOW + 1));
    assert_eq!(used(NOW + TOUCH_INTERVAL_MS), Some(NOW + 1));
    assert_eq!(
        used(NOW + 1 + TOUCH_INTERVAL_MS),
        Some(NOW + 1 + TOUCH_INTERVAL_MS)
    );
    assert_eq!(
        db.token(alice.id, "ci", NOW).unwrap().unwrap().last_used_at,
        Some(NOW + 1 + TOUCH_INTERVAL_MS)
    );
    assert!(use_due(None, 0));
    assert!(use_due(Some(0), TOUCH_INTERVAL_MS));
    assert!(!use_due(Some(1), TOUCH_INTERVAL_MS));
    // The owner is read at every lookup: a new role is seen at once.
    let _ = db
        .set_role(alice.id, Role::Admin, None, NOW + 2 * TOUCH_INTERVAL_MS)
        .unwrap();
    let TokenLookup::Active(token) = db
        .find_token(&secret(1).hash, NOW + 2 * TOUCH_INTERVAL_MS)
        .unwrap()
    else {
        panic!("not active")
    };
    assert_eq!(token.owner.role, Role::Admin);
    assert_eq!(db.find_token(&[0; 32], NOW).unwrap(), TokenLookup::Unknown);
}

#[test]
fn an_account_holds_a_bounded_number_of_tokens() {
    let (_dir, db) = db();
    let alice = person(&db, "alice", Role::User);
    for index in 0..MAX_TOKENS_PER_ACCOUNT {
        let byte = u8::try_from(index).unwrap();
        let (change, _, _) = put(
            &db,
            &alice,
            &format!("t{index}"),
            &fields(&[], None),
            byte,
            NOW,
        );
        assert_eq!(change, Change::Created);
    }
    assert_eq!(
        db.put_token(
            alice.id,
            "one-more",
            &fields(&[], None),
            &secret(200),
            &Preconditions::default(),
            &ctx(NOW, false)
        )
        .unwrap(),
        TokenWrite::LimitReached
    );
    // Changing an existing one is still possible.
    let (change, _, _) = put(&db, &alice, "t0", &fields(&["sites:read"], None), 201, NOW);
    assert_eq!(change, Change::Updated);
    assert_eq!(
        db.put_token(
            9999,
            "ci",
            &fields(&[], None),
            &secret(202),
            &Preconditions::default(),
            &ctx(NOW, false)
        )
        .unwrap(),
        TokenWrite::UnknownOwner
    );
}

#[test]
fn stored_values_are_checked() {
    let (_dir, db) = db();
    let alice = person(&db, "alice", Role::User);
    let _ = put(&db, &alice, "ci", &fields(&["sites:read"], None), 1, NOW);
    let _rows = db
        .lock()
        .unwrap()
        .execute("UPDATE api_tokens SET scopes = 'sites:read root:write'", [])
        .unwrap();
    assert!(matches!(
        db.token(alice.id, "ci", NOW),
        Err(DbError::Corrupt("a stored token scope is unknown"))
    ));
    assert!(matches!(
        db.find_token(&secret(1).hash, NOW),
        Err(DbError::Corrupt(_))
    ));
    // An empty list is no scope at all.
    let _rows = db
        .lock()
        .unwrap()
        .execute("UPDATE api_tokens SET scopes = ''", [])
        .unwrap();
    assert_eq!(
        db.token(alice.id, "ci", NOW).unwrap().unwrap().scopes,
        Scopes::none()
    );
    // The table refuses a hash or a prefix of the wrong length.
    let refused = db.lock().unwrap().execute(
        "INSERT INTO api_tokens (user_id, name, token_hash, prefix, scopes, created_at, updated_at)
         VALUES (?1, 'x', x'00', 'sct_00000000', '', 0, 0)",
        [alice.id],
    );
    assert!(refused.is_err());
    let refused = db.lock().unwrap().execute(
        "INSERT INTO api_tokens (user_id, name, token_hash, prefix, scopes, created_at, updated_at)
         VALUES (?1, 'x', zeroblob(32), 'sct_', '', 0, 0)",
        [alice.id],
    );
    assert!(refused.is_err());
}

#[test]
fn scope_text_and_tags() {
    assert_eq!(scope_text(&Scopes::none()), "");
    assert_eq!(
        scope_text(&Scopes::parse(["tokens:read", "sites:write"]).unwrap()),
        "sites:write tokens:read"
    );
    let scopes = Scopes::parse(["sites:read"]).unwrap();
    let tag = token_etag(1, "ci", &scopes, None);
    assert_eq!(tag.len(), 32);
    assert_eq!(tag, token_etag(1, "ci", &scopes, None));
    assert_ne!(tag, token_etag(2, "ci", &scopes, None));
    assert_ne!(tag, token_etag(1, "cd", &scopes, None));
    assert_ne!(tag, token_etag(1, "ci", &Scopes::none(), None));
    assert_ne!(tag, token_etag(1, "ci", &scopes, Some(0)));
    assert_ne!(
        token_etag(1, "ci", &scopes, Some(0)),
        token_etag(1, "ci", &scopes, Some(1))
    );
    let token = ApiToken {
        id: 1,
        owner: User {
            id: 1,
            login: "alice".to_owned(),
            kind: UserKind::Person,
            role: Role::User,
            created_at: 0,
        },
        name: "ci".to_owned(),
        prefix: "sct_00000000".to_owned(),
        scopes,
        expires_at: Some(10),
        created_at: 0,
        updated_at: 0,
        last_used_at: None,
    };
    assert_eq!(token.entity_tag().unwrap().opaque(), token.etag());
    assert!(!token.is_expired(9));
    assert!(token.is_expired(10));
    assert!(
        !ApiToken {
            expires_at: None,
            ..token
        }
        .is_expired(i64::MAX)
    );
}

fn login(name: &str) -> Login {
    Login::parse(name).unwrap()
}

fn service_written(outcome: ServiceWrite) -> (Change, Option<User>, User) {
    match outcome {
        ServiceWrite::Written {
            change,
            previous,
            current,
        } => (change, previous, current),
        _ => panic!("the service account was not written"),
    }
}

#[test]
fn service_accounts_are_resources_keyed_by_login() {
    let (_dir, db) = db();
    let robot = login("robot");
    let none = Preconditions::default();
    let (change, previous, created) = service_written(
        db.put_service_account(&robot, Role::User, &none, &ctx(NOW, false))
            .unwrap(),
    );
    assert_eq!(change, Change::Created);
    assert_eq!(previous, None);
    assert_eq!(created.kind, UserKind::Service);
    assert_eq!(created.role, Role::User);
    assert_eq!(created.login, "robot");
    assert_eq!(db.service_account(&robot).unwrap(), Some(created.clone()));
    assert_eq!(
        db.service_accounts().unwrap(),
        std::slice::from_ref(&created)
    );
    let (change, _, same) = service_written(
        db.put_service_account(&robot, Role::User, &none, &ctx(NOW + 1, false))
            .unwrap(),
    );
    assert_eq!(change, Change::Unchanged);
    assert_eq!(same, created);
    let tag = Preconditions {
        if_match: Some(
            Condition::parse(&format!("\"{}\"", service_account_etag(&created))).unwrap(),
        ),
        if_none_match: None,
    };
    assert_eq!(
        db.put_service_account(&robot, Role::Admin, &if_match("0"), &ctx(NOW + 2, false))
            .unwrap(),
        ServiceWrite::PreconditionFailed
    );
    let (change, previous, admin) = service_written(
        db.put_service_account(&robot, Role::Admin, &tag, &ctx(NOW + 2, false))
            .unwrap(),
    );
    assert_eq!(change, Change::Updated);
    assert_eq!(previous, Some(created.clone()));
    assert_eq!(admin.role, Role::Admin);
    assert_ne!(service_account_etag(&admin), service_account_etag(&created));
    // A dry run changes nothing.
    let (change, _, _) = service_written(
        db.put_service_account(&login("other"), Role::User, &none, &ctx(NOW, true))
            .unwrap(),
    );
    assert_eq!(change, Change::Created);
    assert_eq!(db.service_account(&login("other")).unwrap(), None);
    // A person's name is never a service account, and a person is never listed.
    let alice = person(&db, "alice", Role::Admin);
    assert_eq!(
        db.put_service_account(&login("alice"), Role::User, &none, &ctx(NOW, false))
            .unwrap(),
        ServiceWrite::PersonExists
    );
    assert_eq!(db.service_account(&login("alice")).unwrap(), None);
    assert_eq!(db.service_accounts().unwrap(), std::slice::from_ref(&admin));
    assert_eq!(
        db.delete_service_account(&login("alice"), &none, &ctx(NOW, false))
            .unwrap(),
        ServiceDelete::NotFound
    );
    assert!(db.user(alice.id).unwrap().is_some());
    // A service account cannot log in interactively.
    assert!(matches!(
        db.create_session(
            &crate::NewSession {
                user_id: admin.id,
                token_hash: [1; 32],
                csrf_hash: [2; 32],
                replaces: None,
                max_per_user: None,
            },
            &stuffcloud_core::session::Timeouts::default(),
            NOW
        ),
        Err(DbError::NoInteractiveLogin(_))
    ));
}

#[test]
fn deleting_a_service_account_revokes_its_tokens() {
    let (_dir, db) = db();
    let robot = login("robot");
    let none = Preconditions::default();
    let (_, _, account) = service_written(
        db.put_service_account(&robot, Role::Admin, &none, &ctx(NOW, false))
            .unwrap(),
    );
    let (_, _, token) = put(
        &db,
        &account,
        "deploy",
        &fields(&["sites:write"], None),
        1,
        NOW,
    );
    assert_eq!(
        db.delete_service_account(&robot, &if_match("0"), &ctx(NOW, false))
            .unwrap(),
        ServiceDelete::PreconditionFailed
    );
    assert_eq!(
        db.delete_service_account(&robot, &none, &ctx(NOW, true))
            .unwrap(),
        ServiceDelete::Deleted(account.clone())
    );
    assert!(matches!(
        db.find_token(&secret(1).hash, NOW).unwrap(),
        TokenLookup::Active(_)
    ));
    assert_eq!(
        db.delete_service_account(&robot, &none, &ctx(NOW + 1, false))
            .unwrap(),
        ServiceDelete::Deleted(account.clone())
    );
    assert_eq!(
        db.find_token(&secret(1).hash, NOW + 1).unwrap(),
        TokenLookup::Unknown
    );
    assert_eq!(db.service_account(&robot).unwrap(), None);
    assert_eq!(db.user(account.id).unwrap(), None);
    assert_eq!(
        db.delete_service_account(&robot, &none, &ctx(NOW + 2, false))
            .unwrap(),
        ServiceDelete::NotFound
    );
    let actions: Vec<(String, String, String)> = db
        .audit_log()
        .unwrap()
        .into_iter()
        .filter(|entry| entry.category == "security")
        .map(|entry| (entry.action, entry.kind, entry.key))
        .collect();
    assert_eq!(
        actions,
        [
            (
                "user.created".to_owned(),
                "user".to_owned(),
                account.id.to_string()
            ),
            (
                "token.created".to_owned(),
                "token".to_owned(),
                token.id.to_string()
            ),
            (
                "token.revoked".to_owned(),
                "token".to_owned(),
                token.id.to_string()
            ),
            (
                "user.deleted".to_owned(),
                "user".to_owned(),
                account.id.to_string()
            ),
        ]
    );
}

#[test]
fn the_bootstrap_creates_a_service_account_with_its_token() {
    let (_dir, db) = db();
    let robot = login("automation");
    let with = fields(&["admin:settings:write"], Some(NOW + 1000));
    let issued = secret(7);
    let token = BootstrapToken {
        login: &robot,
        name: "bootstrap",
        fields: &with,
        secret: &issued,
    };
    assert_eq!(
        db.bootstrap_with(&[], None, Some(&token), NOW).unwrap(),
        BootstrapOutcome::Applied {
            changes: Vec::new()
        }
    );
    let account = db.service_account(&robot).unwrap().unwrap();
    assert_eq!(account.role, Role::Admin);
    let TokenLookup::Active(found) = db.find_token(&issued.hash, NOW).unwrap() else {
        panic!("no token")
    };
    assert_eq!(found.owner.id, account.id);
    assert_eq!(found.name, "bootstrap");
    assert_eq!(found.scopes, with.scopes);
    assert_eq!(found.prefix, "sct_07070707");
    // A later start changes nothing, also with another secret.
    let other = secret(8);
    let later = BootstrapToken {
        secret: &other,
        ..token
    };
    assert!(matches!(
        db.bootstrap_with(&[], None, Some(&later), NOW + 1).unwrap(),
        BootstrapOutcome::AlreadyDone { .. }
    ));
    assert_eq!(
        db.find_token(&other.hash, NOW + 1).unwrap(),
        TokenLookup::Unknown
    );
    let actors: Vec<(Option<String>, String)> = db
        .audit_log()
        .unwrap()
        .into_iter()
        .filter(|entry| entry.category == "security")
        .map(|entry| (entry.actor, entry.action))
        .collect();
    assert_eq!(
        actors,
        [
            (Some("bootstrap".to_owned()), "user.created".to_owned()),
            (Some("bootstrap".to_owned()), "token.created".to_owned()),
        ]
    );
}

#[test]
fn no_audit_row_holds_a_name_a_prefix_or_a_hash() {
    let (_dir, db) = db();
    let alice = person(&db, "alice", Role::User);
    let _ = put(
        &db,
        &alice,
        "secret-name",
        &fields(&["sites:read"], None),
        0xab,
        NOW,
    );
    let _ = db
        .rotate_token(
            alice.id,
            "secret-name",
            &secret(0xcd),
            &Preconditions::default(),
            &ctx(NOW + 1, false),
        )
        .unwrap();
    let _ = db
        .revoke_token(
            alice.id,
            "secret-name",
            &Preconditions::default(),
            &ctx(NOW + 2, false),
        )
        .unwrap();
    for entry in db.audit_log().unwrap() {
        let text = format!("{entry:?}");
        for forbidden in ["secret-name", "sct_", "abab", "cdcd", "alice"] {
            assert!(!text.contains(forbidden), "{text}");
        }
    }
}
