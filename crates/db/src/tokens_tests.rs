//! Tests of [`crate::tokens`].

use stuffcloud_core::account::Login;
use stuffcloud_core::etag::Condition;
use stuffcloud_core::scope::Scopes;
use stuffcloud_core::session::{Role, UserKind};
use stuffcloud_core::token::Token;

use super::*;
use crate::store::BootstrapOutcome;
use crate::{AuditEntry, BUSY_TIMEOUT, TOUCH_INTERVAL_MS, token_hash};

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
        issued_by: None,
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
            None,
            &Preconditions::default(),
            &ctx(NOW + 2, true),
        )
        .unwrap();
    assert!(matches!(rotated, TokenRotate::Rotated { .. }));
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
    assert_eq!(
        revoked,
        TokenRevoke::Revoked {
            token: Box::new(created.clone()),
            descendants: vec![]
        }
    );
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
        db.rotate_token(alice.id, "ci", &secret(2), None, &stale, &ctx(NOW, false))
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
    let TokenRotate::Rotated { token: rotated, .. } = db
        .rotate_token(alice.id, "ci", &secret(4), None, &tag, &ctx(NOW + 2, false))
        .unwrap()
    else {
        panic!("not rotated")
    };
    assert_eq!(rotated.etag(), updated.etag());
    assert_eq!(
        db.revoke_token(alice.id, "ci", &tag, &ctx(NOW + 3, false))
            .unwrap(),
        TokenRevoke::Revoked {
            token: rotated,
            descendants: vec![]
        }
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
            None,
            &Preconditions::default(),
            &ctx(NOW + 2 * TOUCH_INTERVAL_MS, false),
        )
        .unwrap();
    let TokenRotate::Rotated { token: rotated, .. } = rotated else {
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
            None,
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
        TokenRevoke::Revoked {
            token: Box::new(ApiToken {
                last_used_at: Some(NOW),
                ..created.clone()
            }),
            descendants: vec![]
        }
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
    assert!(
        db.tokens_of(alice.id, NOW + 100).unwrap().is_empty(),
        "expired: not in the list"
    );
    assert!(
        db.all_tokens(NOW + 100).unwrap().is_empty(),
        "expired: not in the list"
    );
    assert_eq!(db.tokens_of(alice.id, NOW + 99).unwrap().len(), 1);
    assert_eq!(db.all_tokens(NOW + 99).unwrap().len(), 1);
    // Rotating or revoking it finds nothing and leaves the row for the purge.
    assert_eq!(
        db.rotate_token(
            alice.id,
            "ci",
            &secret(2),
            None,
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
        TokenLookup::Expired
    );
    assert_eq!(db.purge_expired_api_tokens(NOW + 200).unwrap(), 1);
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
    assert!(!use_due(Some(TOUCH_INTERVAL_MS), 0));
    assert!(use_due(Some(TOUCH_INTERVAL_MS + 1), 0));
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
    assert_eq!(
        db.find_token(&[0; 32].into(), NOW).unwrap(),
        TokenLookup::Unknown
    );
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

/// #306: an expired token that the purge has not deleted yet took a place of the limit, although
/// no list showed it: nobody could find what to revoke.
#[test]
fn an_expired_token_takes_no_place_of_the_limit() {
    let (_dir, db) = db();
    let alice = person(&db, "alice", Role::User);
    let bob = person(&db, "bob", Role::User);
    let end = NOW + 1000;
    for index in 0..MAX_TOKENS_PER_ACCOUNT {
        let byte = u8::try_from(index).unwrap();
        // The first two expire.
        let expires_at = (index < 2).then_some(end);
        let with = fields(&[], expires_at);
        let _ = put(&db, &alice, &format!("t{index}"), &with, byte, NOW);
    }
    let _ = put(&db, &bob, "his", &fields(&[], Some(end)), 150, NOW);
    let try_put = |name: &str, byte: u8, now: i64, dry_run: bool| {
        db.put_token(
            alice.id,
            name,
            &fields(&[], None),
            &secret(byte),
            &Preconditions::default(),
            &ctx(now, dry_run),
        )
        .unwrap()
    };
    // One millisecond before the expiry all hundred are live.
    assert_eq!(db.tokens_of(alice.id, end - 1).unwrap().len(), 100);
    assert_eq!(
        try_put("new", 200, end - 1, false),
        TokenWrite::LimitReached
    );
    assert_eq!(try_put("new", 200, end - 1, true), TokenWrite::LimitReached);
    // At the expiry two places are free, exactly two, without a purge in between.
    assert_eq!(db.tokens_of(alice.id, end).unwrap().len(), 98);
    assert!(matches!(
        try_put("new", 200, end, true),
        TokenWrite::Written(_)
    ));
    assert_eq!(written(try_put("new", 200, end, false)).0, Change::Created);
    assert_eq!(
        written(try_put("newer", 201, end, false)).0,
        Change::Created
    );
    assert_eq!(db.tokens_of(alice.id, end).unwrap().len(), 100);
    assert_eq!(try_put("newest", 202, end, false), TokenWrite::LimitReached);
    // Alice's expired rows went with her first create (#337); bob's is still the purge's.
    assert_eq!(rows(&db, alice.id), 100);
    assert_eq!(db.purge_expired_api_tokens(end).unwrap(), 1);
    assert_eq!(db.tokens_of(alice.id, end).unwrap().len(), 100);
}

/// All rows of an account, expired ones included.
fn rows(db: &Database, owner: i64) -> usize {
    count_tokens(&db.lock().unwrap(), owner).unwrap()
}

/// #337: only live tokens counted, so tokens that lived for a moment filled the table until the
/// purge.
#[test]
fn expired_tokens_never_pile_up() {
    let (_dir, db) = db();
    let alice = person(&db, "alice", Role::User);
    let bob = person(&db, "bob", Role::User);
    let _ = put(&db, &bob, "his", &fields(&[], Some(NOW + 1)), 250, NOW);
    for round in 0..3_u8 {
        let now = NOW + i64::from(round) * 10;
        for index in 0..60_u8 {
            let name = format!("t{round}-{index}");
            let with = fields(&[], Some(now + 1));
            let _ = put(&db, &alice, &name, &with, round * 60 + index, now);
        }
        // The 60 of the round before went with the first create of this one, each audited.
        assert_eq!(rows(&db, alice.id), 60);
    }
    let expired = security(&db)
        .into_iter()
        .filter(|entry| entry.1 == "token.expired")
        .count();
    assert_eq!(expired, 120);
    // A dry run and a refused write delete nothing, and nobody touches another account.
    let later = NOW + 1000;
    let dry = db.put_token(
        alice.id,
        "dry",
        &fields(&[], None),
        &secret(251),
        &Preconditions::default(),
        &ctx(later, true),
    );
    assert!(matches!(dry.unwrap(), TokenWrite::Written(_)));
    assert_eq!((rows(&db, alice.id), rows(&db, bob.id)), (60, 1));
}

/// A sender whose expired issuer waits for the purge stays valid when it creates tokens; the
/// issuer takes a place meanwhile, so the bound holds in this order too.
#[test]
fn an_expired_issuer_above_the_sender_stays_and_takes_a_place() {
    let (_dir, db) = db();
    let alice = person(&db, "alice", Role::User);
    let wide = &["sites:read", "tokens:write"];
    let end = NOW + 10;
    let (_, _, root) = put(&db, &alice, "root", &fields(wide, Some(end)), 1, NOW);
    let _ = put(&db, &alice, "gone", &fields(&[], Some(end)), 2, NOW);
    let made = fields_by(&db, wide, Some(end), root.id);
    let (_, _, child) = put(&db, &alice, "child", &made, 3, NOW);
    let _ = put(&db, &alice, "child", &fields(wide, None), 3, NOW + 1);
    let with = fields_by(&db, &["sites:read"], None, child.id);
    for index in 0..98_u8 {
        let name = format!("n{index}");
        let write = put_by(&db, &alice, &name, &with, 10 + index, end);
        assert!(matches!(write, TokenWrite::Written(_)), "{index}");
    }
    // `gone` went, `root` did not: 98 new ones, the sender and its issuer.
    assert_eq!(rows(&db, alice.id), 100);
    let refused = put_by(&db, &alice, "more", &with, 200, end);
    assert_eq!(refused, TokenWrite::LimitReached);
    assert!(live(&db, 3, end));
    // Its owner's session is no such sender: the issuer goes, with what descends from it.
    let _ = put(&db, &alice, "by-hand", &fields(&[], None), 201, end);
    assert_eq!(rows(&db, alice.id), 1);
    assert!(!live(&db, 3, end));
}

/// #337: the purge deletes a batch in each transaction.
#[test]
fn a_purge_goes_in_batches() {
    let (_dir, db) = db();
    for (login, count, first) in [("alice", 100_u8, 0), ("bob", 1, 100)] {
        let user = person(&db, login, Role::User);
        for index in 0..count {
            let with = fields(&[], Some(NOW + 1));
            let _ = put(&db, &user, &format!("t{index}"), &with, first + index, NOW);
        }
    }
    assert_eq!(db.purge_expired_api_tokens(NOW + 1).unwrap(), PURGE_BATCH);
    assert_eq!(db.purge_expired_api_tokens(NOW + 1).unwrap(), 1);
    assert_eq!(db.purge_expired_api_tokens(NOW + 1).unwrap(), 0);
}

/// #337: the token with a secret that everybody knows goes with everything it made.
#[test]
fn a_token_with_a_known_secret_is_revoked() {
    let (_dir, db) = db();
    let alice = person(&db, "alice", Role::User);
    let wide = &["sites:read", "tokens:write"];
    let (_, _, known) = put(&db, &alice, "known", &fields(wide, None), 1, NOW);
    let made = fields_by(&db, &["sites:read"], None, known.id);
    let (_, _, child) = put(&db, &alice, "child", &made, 2, NOW);
    let _ = put(&db, &alice, "other", &fields(wide, None), 3, NOW);
    assert_eq!(db.revoke_known_secret(&secret(9).hash, NOW).unwrap(), None);
    let before = security(&db).len();
    let (token, cascaded) = db
        .revoke_known_secret(&secret(1).hash, NOW + 1)
        .unwrap()
        .unwrap();
    assert_eq!((token.id, cascaded), (known.id, 1));
    assert!(!live(&db, 1, NOW + 1));
    assert!(!live(&db, 2, NOW + 1));
    assert!(live(&db, 3, NOW + 1));
    let audited: Vec<_> = security(&db).into_iter().skip(before).collect();
    assert_eq!(audited.len(), 3);
    assert_eq!(audited[0], row(None, "token.known_secret", known.id));
    assert!(audited.contains(&row(None, "token.revoked", known.id)));
    assert!(audited.contains(&row(None, "token.revoked", child.id)));
    assert_eq!(
        db.revoke_known_secret(&secret(1).hash, NOW + 2).unwrap(),
        None
    );
}

/// Writes the stored scopes of the token `id` behind the back of the store, as a newer release
/// would have.
fn store_scopes(db: &Database, id: i64, scopes: &str) {
    let rows = db
        .lock()
        .unwrap()
        .execute(
            "UPDATE api_tokens SET scopes = ?1 WHERE id = ?2",
            params![scopes, id],
        )
        .unwrap();
    assert_eq!(rows, 1);
}

fn stored_scopes(db: &Database, id: i64) -> String {
    db.lock()
        .unwrap()
        .query_row("SELECT scopes FROM api_tokens WHERE id = ?1", [id], |row| {
            row.get(0)
        })
        .unwrap()
}

/// #306: one scope of a newer release (after a rollback) made every list fail, so the token could
/// not be found to revoke it. It grants nothing now, and everything else goes on.
#[test]
fn a_stored_scope_this_build_does_not_know_grants_nothing_and_breaks_nothing() {
    let (_dir, db) = db();
    let alice = person(&db, "alice", Role::Admin);
    let (_, _, ci) = put(&db, &alice, "ci", &fields(&["sites:read"], None), 1, NOW);
    let (_, _, other) = put(&db, &alice, "other", &fields(&["sites:read"], None), 2, NOW);
    assert!(!ci.unknown_scopes);
    store_scopes(&db, ci.id, "future:write sites:read");
    let read = db.token(alice.id, "ci", NOW).unwrap().unwrap();
    assert_eq!(read.scopes, Scopes::parse(["sites:read"]).unwrap());
    assert!(read.unknown_scopes);
    assert_eq!(read.etag(), ci.etag());
    assert_eq!(db.tokens_of(alice.id, NOW).unwrap(), [read.clone(), other]);
    assert_eq!(db.all_tokens(NOW).unwrap().len(), 2);
    let TokenLookup::Active(found) = db.find_token(&secret(1).hash, NOW).unwrap() else {
        panic!("not active")
    };
    assert_eq!(found.scopes, read.scopes);
    // A token with nothing but unknown scopes can do nothing, and is listed too.
    store_scopes(&db, ci.id, "future:write");
    let read = db.token(alice.id, "ci", NOW).unwrap().unwrap();
    assert_eq!(read.scopes, Scopes::none());
    assert!(read.unknown_scopes);
    assert!(matches!(
        revoke(&db, &alice, "ci", NOW + 1, false),
        TokenRevoke::Revoked { .. }
    ));
    assert_eq!(
        db.find_token(&secret(1).hash, NOW).unwrap(),
        TokenLookup::Unknown
    );
}

/// The scope nobody could see must not come back with the next upgrade: every write of the token
/// drops it, also one that asks for exactly what was shown.
#[test]
fn a_write_of_a_token_drops_the_scopes_this_build_does_not_know() {
    let (_dir, db) = db();
    let alice = person(&db, "alice", Role::Admin);
    let shown = fields(&["sites:read"], None);
    let (_, _, ci) = put(&db, &alice, "ci", &shown, 1, NOW);
    store_scopes(&db, ci.id, "future:write sites:read");
    // A dry run says so and keeps the row.
    let would = db
        .put_token(
            alice.id,
            "ci",
            &shown,
            &secret(9),
            &Preconditions::default(),
            &ctx(NOW + 1, true),
        )
        .unwrap();
    assert_eq!(written(would).0, Change::Updated);
    assert_eq!(stored_scopes(&db, ci.id), "future:write sites:read");
    let (change, previous, current) = put(&db, &alice, "ci", &shown, 9, NOW + 1);
    assert_eq!(change, Change::Updated);
    assert!(previous.unwrap().unknown_scopes);
    assert!(!current.unknown_scopes);
    assert_eq!(stored_scopes(&db, ci.id), "sites:read");
    assert_eq!(db.token(alice.id, "ci", NOW + 1).unwrap(), Some(current));
    assert_eq!(
        put(&db, &alice, "ci", &shown, 9, NOW + 2).0,
        Change::Unchanged
    );
    // A rotation: the new secret holds what the check of the rotation saw.
    store_scopes(&db, ci.id, "future:write sites:read");
    let TokenRotate::Rotated { token, .. } = rotate_by(&db, &alice, "ci", None, 3, NOW + 3) else {
        panic!("not rotated")
    };
    assert!(!token.unknown_scopes);
    assert_eq!(stored_scopes(&db, ci.id), "sites:read");
    assert_eq!(db.token(alice.id, "ci", NOW + 3).unwrap(), Some(*token));
}

/// A child with an unknown scope may hold what its issuer has just lost, so narrowing the issuer
/// revokes it; a change that touches no child with one keeps the children.
#[test]
fn narrowing_a_token_revokes_a_child_with_an_unknown_scope() {
    let (_dir, db) = db();
    let family = family(&db);
    store_scopes(&db, family.child.id, "future:write sites:write");
    let with = fields(&["sites:write"], None);
    let TokenWrite::Written(written) = put_by(&db, &family.alice, "root", &with, 40, NOW + 1)
    else {
        panic!("not written")
    };
    // The child and the grandchild go; the other child lies within the narrowed root.
    assert_eq!(
        names(&written.revoked),
        [pair("alice", "child"), pair("alice", "grandchild")]
    );
    assert_eq!(live_names(&db), ["loner", "root", "other"]);
}

/// The names of every live token, by owner and name.
fn live_names(db: &Database) -> Vec<String> {
    db.all_tokens(NOW + 5)
        .unwrap()
        .into_iter()
        .map(|token| token.name)
        .collect()
}

/// #306: a use that could not be written down (a full disk, a lock of the host's command line)
/// refused a valid token, and every later request with it too.
#[test]
fn a_token_is_valid_when_its_use_cannot_be_recorded() {
    let (_dir, db) = db();
    let alice = person(&db, "alice", Role::User);
    let _ = put(&db, &alice, "ci", &fields(&["sites:read"], None), 1, NOW);
    db.lock()
        .unwrap()
        .execute_batch(
            "CREATE TRIGGER injected BEFORE UPDATE OF last_used_at ON api_tokens
             BEGIN SELECT RAISE(ABORT, 'injected failure'); END;",
        )
        .unwrap();
    let lookup = |now: i64| {
        let mut noted = Vec::new();
        let found = db
            .find_token_noting(&secret(1).hash, now, |error| noted.push(error.to_string()))
            .unwrap();
        let TokenLookup::Active(token) = found else {
            panic!("not active")
        };
        (token.last_used_at, noted)
    };
    // Every lookup accepts it, says why the use is missing, and claims no use.
    for now in [NOW, NOW + 1] {
        let (last_used_at, noted) = lookup(now);
        assert_eq!(last_used_at, None);
        assert_eq!(noted, ["sqlite: injected failure"]);
    }
    assert!(live(&db, 1, NOW + 2));
    // An unknown token stays unknown, and there is no use to note.
    let unknown = db
        .find_token_noting(&secret(2).hash, NOW, |_error| panic!("nothing was written"))
        .unwrap();
    assert_eq!(unknown, TokenLookup::Unknown);
    db.lock()
        .unwrap()
        .execute_batch("DROP TRIGGER injected")
        .unwrap();
    // Once it works again the next use is recorded, and nothing is noted.
    assert_eq!(lookup(NOW + 3), (Some(NOW + 3), Vec::new()));
    assert_eq!(lookup(NOW + 4), (Some(NOW + 3), Vec::new()));
}

/// #337: while another process held the write lock, every request with a token waited five seconds
/// for the write of its last use, and everybody else for the connection.
#[test]
fn a_locked_database_does_not_hold_up_a_token() {
    let (dir, db) = db();
    let alice = person(&db, "alice", Role::User);
    let _ = put(&db, &alice, "ci", &fields(&["sites:read"], None), 1, NOW);
    let other = Connection::open(dir.path().join("tokens.sqlite3")).unwrap();
    let timeout = || -> i64 {
        db.lock()
            .unwrap()
            .query_row("PRAGMA busy_timeout", [], |row| row.get(0))
            .unwrap()
    };
    let lookup = |now: i64| {
        let mut noted = Vec::new();
        let found = db
            .find_token_noting(&secret(1).hash, now, |error| noted.push(error.to_string()))
            .unwrap();
        let TokenLookup::Active(token) = found else {
            panic!("not active")
        };
        (token.last_used_at, noted)
    };
    other.execute_batch("BEGIN IMMEDIATE").unwrap();
    // The lock is held all the time, so a write that waits for it waits its whole timeout.
    let started = std::time::Instant::now();
    let (last_used_at, noted) = lookup(NOW);
    assert!(started.elapsed() < BUSY_TIMEOUT);
    assert_eq!(last_used_at, None);
    assert_eq!(noted, ["sqlite: database is locked"]);
    // Every other write keeps its patience.
    assert_eq!(timeout(), 5000);
    other.execute_batch("ROLLBACK").unwrap();
    assert_eq!(lookup(NOW + 1), (Some(NOW + 1), Vec::new()));
    assert_eq!(timeout(), 5000);
}

/// #300: the hashes that tell a live token from a guess.
#[test]
fn the_hashes_of_the_live_tokens() {
    let (_dir, db) = db();
    assert!(db.live_token_hashes(NOW).unwrap().is_empty());
    let alice = person(&db, "alice", Role::User);
    let bob = person(&db, "bob", Role::User);
    let _ = put(&db, &alice, "ever", &fields(&[], None), 1, NOW);
    let _ = put(&db, &bob, "short", &fields(&[], Some(NOW + 10)), 2, NOW);
    let hashes = |now: i64| db.live_token_hashes(now).unwrap();
    assert_eq!(
        hashes(NOW + 9),
        HashSet::from([secret(1).hash, secret(2).hash])
    );
    assert_eq!(hashes(NOW + 10), HashSet::from([secret(1).hash]));
    let _ = rotate_by(&db, &alice, "ever", None, 3, NOW + 10);
    assert_eq!(hashes(NOW + 10), HashSet::from([secret(3).hash]));
    let _ = revoke(&db, &alice, "ever", NOW + 11, false);
    assert!(hashes(NOW + 11).is_empty());
}

/// A token whose expired issuer still waits for the purge writes over that issuer's name: the
/// expired one goes with everything it made, the sender included, so the write is refused as
/// one of a token that is gone, and not with an error of the database.
#[test]
fn a_token_that_replaces_its_expired_issuer_is_gone_with_it() {
    let (_dir, db) = db();
    let alice = person(&db, "alice", Role::User);
    let wide = &["sites:read", "tokens:write"];
    let (_, _, root) = put(&db, &alice, "root", &fields(wide, Some(NOW + 10)), 1, NOW);
    let made = fields_by(&db, wide, Some(NOW + 10), root.id);
    let (_, _, child) = put(&db, &alice, "child", &made, 2, NOW);
    // Its owner's session lifts the expiry of the child.
    let _ = put(&db, &alice, "child", &fields(wide, None), 3, NOW + 1);
    let with = fields_by(&db, &["sites:read"], None, child.id);
    let refused = put_by(&db, &alice, "root", &with, 4, NOW + 10);
    assert_eq!(refused, TokenWrite::IssuerGone);
    // Another name is free for it until the purge.
    assert!(matches!(
        put_by(&db, &alice, "fresh", &with, 5, NOW + 10),
        TokenWrite::Written(_)
    ));
}

#[test]
fn stored_values_are_checked() {
    let (_dir, db) = db();
    let alice = person(&db, "alice", Role::User);
    let _ = put(&db, &alice, "ci", &fields(&["sites:read"], None), 1, NOW);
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
        unknown_scopes: false,
        expires_at: Some(10),
        created_at: 0,
        updated_at: 0,
        last_used_at: None,
        issued_by: None,
        owner_lacks_factor: false,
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
            ..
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
        db.delete_service_account(&login("alice"), &none, SiteFiles::Go, &ctx(NOW, false))
            .unwrap(),
        ServiceDelete::NotFound
    );
    assert!(db.user(alice.id).unwrap().is_some());
    // A service account cannot log in interactively.
    assert!(matches!(
        db.create_session(
            &crate::NewSession {
                user_id: admin.id,
                token_hash: [1; 32].into(),
                csrf_hash: [2; 32].into(),
                replaces: None,
                max_per_user: None,
            },
            &stuffcloud_core::session::Timeouts::default(),
            NOW
        ),
        Err(DbError::NoInteractiveLogin(_))
    ));
}

/// A higher role wakes the live tokens that had a scope beyond the old one, and only those (#39).
#[test]
fn a_higher_role_names_the_tokens_it_wakes() {
    let (_dir, db) = db();
    let robot = login("robot");
    let set = |role: Role, now: i64| -> Vec<String> {
        let outcome = db
            .put_service_account(&robot, role, &Preconditions::default(), &ctx(now, false))
            .unwrap();
        match outcome {
            ServiceWrite::Written { woken, .. } => {
                woken.into_iter().map(|token| token.name).collect()
            }
            _ => panic!("the service account was not written"),
        }
    };
    assert_eq!(set(Role::Admin, NOW), Vec::<String>::new(), "it is new");
    let account = db.service_account(&robot).unwrap().unwrap();
    for (byte, name, scopes, expires_at) in [
        (1, "awake", ["account:read"].as_slice(), None),
        (2, "blocklist", &["admin:blocklist:read"], None),
        (3, "mixed", &["account:read", "admin:users:read"], None),
        (4, "over", &["admin:blocklist:read"], Some(NOW + 30)),
        (5, "nearly-over", &["admin:blocklist:read"], Some(NOW + 31)),
        (6, "revoked", &["admin:blocklist:read"], None),
    ] {
        let _token = put(&db, &account, name, &fields(scopes, expires_at), byte, NOW);
    }
    let _revoked = revoke(&db, &account, "revoked", NOW + 10, false);
    assert_eq!(set(Role::User, NOW + 20), Vec::<String>::new());
    // The one with a scope of an admin sleeps on.
    assert_eq!(set(Role::Moderator, NOW + 30), ["blocklist", "nearly-over"]);
    assert_eq!(set(Role::Moderator, NOW + 30), Vec::<String>::new());
    assert_eq!(set(Role::Admin, NOW + 40), ["mixed"]);
}

/// #438: what was read of a deleted service account does not fit a new one with its name and role.
#[test]
fn a_tag_does_not_fit_the_next_service_account_with_the_name() {
    let (_dir, db) = db();
    let robot = login("robot");
    let none = Preconditions::default();
    let make = |now: i64| {
        let made = db.put_service_account(&robot, Role::User, &none, &ctx(now, false));
        service_written(made.unwrap()).2
    };
    let old = make(NOW);
    let tag = Preconditions {
        if_match: Some(Condition::parse(&format!("\"{}\"", service_account_etag(&old))).unwrap()),
        if_none_match: None,
    };
    assert!(matches!(
        db.delete_service_account(&robot, &tag, SiteFiles::Go, &ctx(NOW + 1, false))
            .unwrap(),
        ServiceDelete::Deleted { .. }
    ));
    let new = make(NOW + 2);
    assert_ne!(new.id, old.id);
    assert_eq!(
        db.put_service_account(&robot, Role::Admin, &tag, &ctx(NOW + 3, false))
            .unwrap(),
        ServiceWrite::PreconditionFailed
    );
    assert_eq!(
        db.delete_service_account(&robot, &tag, SiteFiles::Go, &ctx(NOW + 3, false))
            .unwrap(),
        ServiceDelete::PreconditionFailed
    );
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
        db.delete_service_account(&robot, &if_match("0"), SiteFiles::Go, &ctx(NOW, false))
            .unwrap(),
        ServiceDelete::PreconditionFailed
    );
    assert_eq!(
        db.delete_service_account(&robot, &none, SiteFiles::Go, &ctx(NOW, true))
            .unwrap(),
        ServiceDelete::Deleted(account.clone())
    );
    assert!(matches!(
        db.find_token(&secret(1).hash, NOW).unwrap(),
        TokenLookup::Active(_)
    ));
    assert_eq!(
        db.delete_service_account(&robot, &none, SiteFiles::Go, &ctx(NOW + 1, false))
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
        db.delete_service_account(&robot, &none, SiteFiles::Go, &ctx(NOW + 2, false))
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
            None,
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

// ----- Provenance and cascading revocation (A-08 review, #299, ADR 0023 addendum) -----

/// The token `id` as the sender of a write, with the hash of its current secret: what a
/// request that authenticated with it carries.
fn acting(db: &Database, id: i64) -> ActingToken {
    let hash = db
        .lock()
        .unwrap()
        .query_row(
            "SELECT token_hash FROM api_tokens WHERE id = ?1",
            [id],
            |row| row.get(0),
        )
        .unwrap();
    ActingToken { id, hash }
}

/// Fields written by the token `issued_by` (with its current secret).
fn fields_by(
    db: &Database,
    scopes: &[&str],
    expires_at: Option<i64>,
    issued_by: i64,
) -> TokenFields {
    TokenFields {
        issued_by: Some(acting(db, issued_by)),
        ..fields(scopes, expires_at)
    }
}

fn ctx_as(now: i64, actor: &str, dry_run: bool) -> WriteContext {
    WriteContext {
        now,
        actor: Some(actor.to_owned()),
        dry_run,
    }
}

fn names(tokens: &[ApiToken]) -> Vec<(String, String)> {
    tokens
        .iter()
        .map(|token| (token.owner.login.clone(), token.name.clone()))
        .collect()
}

fn pair(owner: &str, name: &str) -> (String, String) {
    (owner.to_owned(), name.to_owned())
}

fn revoke(db: &Database, owner: &User, name: &str, now: i64, dry_run: bool) -> TokenRevoke {
    db.revoke_token(
        owner.id,
        name,
        &Preconditions::default(),
        &ctx_as(now, "user:1/token:99", dry_run),
    )
    .unwrap()
}

fn live(db: &Database, secret_byte: u8, now: i64) -> bool {
    matches!(
        db.find_token(&secret(secret_byte).hash, now).unwrap(),
        TokenLookup::Active(_)
    )
}

/// A token and what it made: `root` (alice) made `child` (alice) and `other` (bob); `child`
/// made `grandchild` (alice). `loner` (alice) was made by nobody. Secrets are 1 to 5.
struct Family {
    alice: User,
    bob: User,
    root: ApiToken,
    child: ApiToken,
    grandchild: ApiToken,
    other: ApiToken,
    loner: ApiToken,
}

fn family(db: &Database) -> Family {
    let alice = person(db, "alice", Role::Admin);
    let bob = person(db, "bob", Role::Admin);
    let wide = fields(&["sites:write", "tokens:write"], None);
    let (_, _, root) = put(db, &alice, "root", &wide, 1, NOW);
    let made_by_root = fields_by(db, &["sites:write"], None, root.id);
    let (_, _, child) = put(db, &alice, "child", &made_by_root, 2, NOW);
    let (_, _, grandchild) = put(
        db,
        &alice,
        "grandchild",
        &fields_by(db, &["sites:read"], None, child.id),
        3,
        NOW,
    );
    let (_, _, other) = put(db, &bob, "other", &made_by_root, 4, NOW);
    let (_, _, loner) = put(db, &alice, "loner", &wide, 5, NOW);
    Family {
        alice,
        bob,
        root,
        child,
        grandchild,
        other,
        loner,
    }
}

#[test]
fn a_token_records_the_token_that_made_it() {
    let (_dir, db) = db();
    let family = family(&db);
    assert_eq!(family.root.issued_by, None);
    assert_eq!(family.child.issued_by, Some(family.root.id));
    assert_eq!(family.grandchild.issued_by, Some(family.child.id));
    assert_eq!(family.other.issued_by, Some(family.root.id));
    // Every read returns it: by name, by owner, by owner and name, by the secret.
    assert_eq!(
        db.token(family.alice.id, "child", NOW).unwrap(),
        Some(family.child.clone())
    );
    let of_alice = db.tokens_of(family.alice.id, NOW).unwrap();
    assert_eq!(
        of_alice
            .iter()
            .map(|token| (token.name.as_str(), token.issued_by))
            .collect::<Vec<_>>(),
        [
            ("child", Some(family.root.id)),
            ("grandchild", Some(family.child.id)),
            ("loner", None),
            ("root", None),
        ]
    );
    assert_eq!(db.all_tokens(NOW).unwrap().len(), 5);
    let TokenLookup::Active(found) = db.find_token(&secret(3).hash, NOW).unwrap() else {
        panic!("not active")
    };
    assert_eq!(found.issued_by, Some(family.child.id));
    // The provenance is not part of the entity tag.
    assert_eq!(
        family.child.etag(),
        token_etag(
            family.alice.id,
            "child",
            &family.child.scopes,
            family.child.expires_at
        )
    );
}

#[test]
fn a_change_never_changes_who_made_a_token() {
    let (_dir, db) = db();
    let family = family(&db);
    // A write by the token above it or by a session changes the scopes and keeps the
    // provenance.
    for (byte, issuer) in [(10_u8, Some(family.root.id)), (11, None)] {
        let narrower = TokenFields {
            issued_by: issuer.map(|id| acting(&db, id)),
            ..fields(&["sites:read"], None)
        };
        let (change, _, current) = put(&db, &family.alice, "child", &narrower, byte, NOW + 1);
        assert_eq!(change, Change::Updated);
        assert_eq!(current.issued_by, Some(family.root.id));
        let stored = db
            .token(family.alice.id, "child", NOW + 1)
            .unwrap()
            .unwrap();
        assert_eq!(stored.issued_by, Some(family.root.id));
        let wider = fields(&["sites:write"], None);
        let (change, _, _) = put(&db, &family.alice, "child", &wider, 12, NOW + 2);
        assert_eq!(change, Change::Updated);
    }
    // A token changes itself too, and keeps its own provenance.
    let itself = fields_by(&db, &["sites:read"], None, family.child.id);
    let (change, _, current) = put(&db, &family.alice, "child", &itself, 13, NOW + 3);
    assert_eq!(change, Change::Updated);
    assert_eq!(current.issued_by, Some(family.root.id));
}

#[test]
fn a_token_cannot_be_made_by_a_token_that_is_gone() {
    let (_dir, db) = db();
    let alice = person(&db, "alice", Role::User);
    let gone = TokenFields {
        issued_by: Some(ActingToken {
            id: 999,
            hash: secret(1).hash,
        }),
        ..fields(&["sites:read"], None)
    };
    for dry_run in [true, false] {
        assert_eq!(
            db.put_token(
                alice.id,
                "late",
                &gone,
                &secret(1),
                &Preconditions::default(),
                &ctx(NOW, dry_run)
            )
            .unwrap(),
            TokenWrite::IssuerGone
        );
    }
    assert_eq!(db.token(alice.id, "late", NOW).unwrap(), None);
    assert!(security(&db).is_empty(), "nothing is audited");
    // A token that is gone changes nothing either, not even to the fields the token has
    // (#317): the issuer is looked up for every write, not only for a create.
    let _ = put(&db, &alice, "late", &fields(&["sites:read"], None), 2, NOW);
    assert_eq!(
        db.put_token(
            alice.id,
            "late",
            &gone,
            &secret(3),
            &Preconditions::default(),
            &ctx(NOW + 1, false)
        )
        .unwrap(),
        TokenWrite::IssuerGone
    );
}

#[test]
fn revoking_a_token_revokes_everything_it_made() {
    let (_dir, db) = db();
    let family = family(&db);
    let everything = [
        pair("alice", "child"),
        pair("alice", "grandchild"),
        pair("bob", "other"),
    ];
    // A dry run lists what would go and changes nothing.
    let TokenRevoke::Revoked { token, descendants } =
        revoke(&db, &family.alice, "root", NOW + 1, true)
    else {
        panic!("not revoked")
    };
    assert_eq!(token.id, family.root.id);
    assert_eq!(names(&descendants), everything);
    for byte in 1..=5 {
        assert!(live(&db, byte, NOW + 1), "{byte}");
    }
    assert_eq!(security(&db).len(), 5, "only the five creates");
    // The real revocation.
    let TokenRevoke::Revoked { descendants, .. } =
        revoke(&db, &family.alice, "root", NOW + 2, false)
    else {
        panic!("not revoked")
    };
    assert_eq!(names(&descendants), everything);
    for byte in 1..=4 {
        assert_eq!(
            db.find_token(&secret(byte).hash, NOW + 2).unwrap(),
            TokenLookup::Unknown,
            "{byte}"
        );
    }
    // A token that none of them made is untouched.
    assert!(live(&db, 5, NOW + 2));
    assert_eq!(db.all_tokens(NOW + 2).unwrap().len(), 1);
    // One audit row per token: the parent first, then what it made, all by the revoking actor.
    let revoked: Vec<_> = security(&db).into_iter().skip(5).collect();
    let by = Some("user:1/token:99");
    assert_eq!(
        revoked,
        [
            row(by, "token.revoked", family.root.id),
            row(by, "token.revoked", family.child.id),
            row(by, "token.revoked", family.grandchild.id),
            row(by, "token.revoked", family.other.id),
        ]
    );
    // A token that made nothing lists nothing; a second revocation finds nothing.
    let TokenRevoke::Revoked { token, descendants } =
        revoke(&db, &family.alice, "loner", NOW + 3, false)
    else {
        panic!("not revoked")
    };
    assert_eq!(token.id, family.loner.id);
    assert!(descendants.is_empty(), "it has no descendants");
    assert_eq!(
        revoke(&db, &family.alice, "loner", NOW + 4, false),
        TokenRevoke::NotFound
    );
}

#[test]
fn revoking_a_middle_token_keeps_its_parent_and_siblings() {
    let (_dir, db) = db();
    let family = family(&db);
    let TokenRevoke::Revoked { descendants, .. } =
        revoke(&db, &family.alice, "child", NOW + 1, false)
    else {
        panic!("not revoked")
    };
    assert_eq!(names(&descendants), [pair("alice", "grandchild")]);
    assert!(live(&db, 1, NOW + 1), "the parent stays");
    assert!(live(&db, 4, NOW + 1), "a sibling stays");
    assert!(live(&db, 5, NOW + 1));
    assert!(!live(&db, 2, NOW + 1));
    assert!(!live(&db, 3, NOW + 1));
}

#[test]
fn an_expired_descendant_goes_too_but_is_not_listed() {
    let (_dir, db) = db();
    let alice = person(&db, "alice", Role::User);
    let parent_fields = fields(&["sites:write"], None);
    let (_, _, parent) = put(&db, &alice, "parent", &parent_fields, 1, NOW);
    let (_, _, short) = put(
        &db,
        &alice,
        "short",
        &fields_by(&db, &["sites:read"], Some(NOW + 10), parent.id),
        2,
        NOW,
    );
    let (_, _, long) = put(
        &db,
        &alice,
        "long",
        &fields_by(&db, &["sites:read"], Some(NOW + 100), parent.id),
        3,
        NOW,
    );
    let TokenRevoke::Revoked { descendants, .. } = revoke(&db, &alice, "parent", NOW + 50, false)
    else {
        panic!("not revoked")
    };
    assert_eq!(descendants, std::slice::from_ref(&long));
    assert!(
        db.all_tokens(i64::MIN).unwrap().is_empty(),
        "every row is gone"
    );
    let revoked: Vec<_> = security(&db).into_iter().skip(3).collect();
    let by = Some("user:1/token:99");
    assert_eq!(
        revoked,
        [
            row(by, "token.revoked", parent.id),
            row(by, "token.revoked", long.id),
            row(by, "token.revoked", short.id),
        ]
    );
}

#[test]
fn rotating_a_token_revokes_what_it_made_and_keeps_the_token() {
    let (_dir, db) = db();
    let family = family(&db);
    // A dry run lists and changes nothing.
    let dry = db
        .rotate_token(
            family.alice.id,
            "root",
            &secret(20),
            None,
            &Preconditions::default(),
            &ctx(NOW + 1, true),
        )
        .unwrap();
    let TokenRotate::Rotated { revoked, .. } = dry else {
        panic!("{dry:?}")
    };
    assert_eq!(revoked.len(), 3);
    assert!(live(&db, 2, NOW + 1) && live(&db, 3, NOW + 1) && live(&db, 4, NOW + 1));
    let real = db
        .rotate_token(
            family.alice.id,
            "root",
            &secret(20),
            None,
            &Preconditions::default(),
            &ctx_as(NOW + 2, "user:1/session", false),
        )
        .unwrap();
    let TokenRotate::Rotated { token, revoked } = real else {
        panic!("{real:?}")
    };
    assert_eq!(token.id, family.root.id);
    assert_eq!(token.prefix, "sct_14141414");
    assert_eq!(
        names(&revoked),
        [
            pair("alice", "child"),
            pair("alice", "grandchild"),
            pair("bob", "other")
        ]
    );
    // The token lives on with its new secret; the old secret and everything it made are dead.
    assert!(live(&db, 20, NOW + 2));
    assert!(live(&db, 5, NOW + 2), "an unrelated token stays");
    for byte in 1..=4 {
        assert!(!live(&db, byte, NOW + 2), "{byte}");
    }
    let rows: Vec<_> = security(&db).into_iter().skip(5).collect();
    let by = Some("user:1/session");
    assert_eq!(
        rows,
        [
            row(by, "token.rotated", family.root.id),
            row(by, "token.revoked", family.child.id),
            row(by, "token.revoked", family.grandchild.id),
            row(by, "token.revoked", family.other.id),
        ]
    );
    // A token that made nothing rotates without revoking anything.
    let TokenRotate::Rotated { revoked, .. } = db
        .rotate_token(
            family.alice.id,
            "loner",
            &secret(21),
            None,
            &Preconditions::default(),
            &ctx(NOW + 3, false),
        )
        .unwrap()
    else {
        panic!("not rotated")
    };
    assert!(revoked.is_empty(), "nothing else is revoked");
}

/// A parent `p` (alice, `sites:write tokens:write`) with the children `read` (`sites:read`),
/// `write` (`sites:write`) and `tokens` (`tokens:read`), all ending at `expiry`, and a
/// grandchild `<name>-child` of each. Secrets: `p` 1, the children 2 to 4, the grandchildren
/// 12 to 14.
fn parent_with_children(db: &Database, expiry: Option<i64>) -> (User, ApiToken) {
    let alice = person(db, "alice", Role::Admin);
    let own = fields(&["sites:write", "tokens:write"], expiry);
    let (_, _, parent) = put(db, &alice, "p", &own, 1, NOW);
    for (name, scope, byte) in [
        ("read", "sites:read", 2_u8),
        ("write", "sites:write", 3),
        ("tokens", "tokens:read", 4),
    ] {
        let (_, _, child) = put(
            db,
            &alice,
            name,
            &fields_by(db, &[scope], expiry, parent.id),
            byte,
            NOW,
        );
        let _ = put(
            db,
            &alice,
            &format!("{name}-child"),
            &fields_by(db, &[scope], expiry, child.id),
            byte.saturating_add(10),
            NOW,
        );
    }
    (alice, parent)
}

fn written_with(
    db: &Database,
    owner: &User,
    name: &str,
    with: &TokenFields,
    now: i64,
    dry_run: bool,
) -> WrittenToken {
    match db
        .put_token(
            owner.id,
            name,
            with,
            &secret(99),
            &Preconditions::default(),
            &ctx_as(now, "user:1/session", dry_run),
        )
        .unwrap()
    {
        TokenWrite::Written(written) => *written,
        other => panic!("{other:?}"),
    }
}

fn token_names(db: &Database, owner: &User, now: i64) -> Vec<String> {
    db.tokens_of(owner.id, now)
        .unwrap()
        .into_iter()
        .map(|token| token.name)
        .collect()
}

#[test]
fn narrowing_a_token_revokes_the_children_that_exceed_it() {
    let (_dir, db) = db();
    let (alice, parent) = parent_with_children(&db, None);
    let lost = [pair("alice", "tokens"), pair("alice", "tokens-child")];
    // A dry run lists the children that would go and changes nothing.
    let narrower = fields(&["sites:write"], None);
    let would = written_with(&db, &alice, "p", &narrower, NOW + 1, true);
    assert_eq!(would.change, Change::Updated);
    assert_eq!(names(&would.revoked), lost);
    assert_eq!(db.tokens_of(alice.id, NOW + 1).unwrap().len(), 7);
    // The real write: `tokens:read` is no longer granted by the parent, `sites:*` still is.
    let written = written_with(&db, &alice, "p", &narrower, NOW + 2, false);
    assert_eq!(names(&written.revoked), lost);
    assert_eq!(written.current.scopes, narrower.scopes);
    assert_eq!(
        token_names(&db, &alice, NOW + 2),
        ["p", "read", "read-child", "write", "write-child"]
    );
    let rows: Vec<_> = security(&db).into_iter().skip(7).collect();
    let by = Some("user:1/session");
    assert_eq!(rows.len(), 3);
    assert_eq!(rows[0], row(by, "token.updated", parent.id));
    assert_eq!(rows[1].1, "token.revoked");
    assert_eq!(rows[2].1, "token.revoked");
    // Narrowing again: `read` (`sites:read`) is within `sites:read`, `write` is not.
    let read_only = fields(&["sites:read"], None);
    let written = written_with(&db, &alice, "p", &read_only, NOW + 3, false);
    assert_eq!(
        names(&written.revoked),
        [pair("alice", "write"), pair("alice", "write-child")]
    );
    // Not a narrowing: the same fields, and a wider token, revoke nothing.
    let same = written_with(&db, &alice, "p", &read_only, NOW + 4, false);
    assert_eq!(same.change, Change::Unchanged);
    assert!(same.revoked.is_empty(), "nothing else is revoked");
    let wider = fields(&["sites:write", "tokens:write", "account:read"], None);
    let written = written_with(&db, &alice, "p", &wider, NOW + 5, false);
    assert_eq!(written.change, Change::Updated);
    assert!(written.revoked.is_empty(), "nothing else is revoked");
    assert_eq!(
        token_names(&db, &alice, NOW + 5),
        ["p", "read", "read-child"]
    );
}

#[test]
fn an_earlier_expiry_revokes_the_children_that_would_outlive_it() {
    let (_dir, db) = db();
    let alice = person(&db, "alice", Role::Admin);
    let own = fields(&["sites:write"], None);
    let (_, _, parent) = put(&db, &alice, "p", &own, 1, NOW);
    for (name, expiry, byte) in [
        ("never", None, 2_u8),
        ("late", Some(NOW + 100), 3),
        ("equal", Some(NOW + 60), 4),
        ("early", Some(NOW + 40), 5),
    ] {
        let (_, _, child) = put(
            &db,
            &alice,
            name,
            &fields_by(&db, &["sites:read"], expiry, parent.id),
            byte,
            NOW,
        );
        let _ = put(
            &db,
            &alice,
            &format!("{name}-child"),
            &fields_by(&db, &["sites:read"], expiry, child.id),
            byte.saturating_add(10),
            NOW,
        );
    }
    // The parent now ends at NOW + 60: the child that never ends and the one that ends later
    // outlive it; the one that ends at the same moment and the earlier one do not.
    let ends = fields(&["sites:write"], Some(NOW + 60));
    let written = written_with(&db, &alice, "p", &ends, NOW + 1, false);
    assert_eq!(
        names(&written.revoked),
        [
            pair("alice", "late"),
            pair("alice", "late-child"),
            pair("alice", "never"),
            pair("alice", "never-child"),
        ]
    );
    assert_eq!(
        token_names(&db, &alice, NOW + 1),
        ["early", "early-child", "equal", "equal-child", "p"]
    );
}

#[test]
fn narrowing_never_lists_an_expired_child() {
    let (_dir, db) = db();
    let alice = person(&db, "alice", Role::Admin);
    let own = fields(&["sites:write", "tokens:write"], None);
    let (_, _, parent) = put(&db, &alice, "p", &own, 1, NOW);
    let (_, _, old) = put(
        &db,
        &alice,
        "old",
        &fields_by(&db, &["tokens:read"], Some(NOW + 10), parent.id),
        2,
        NOW,
    );
    let (_, _, young) = put(
        &db,
        &alice,
        "young",
        &fields_by(&db, &["tokens:read"], Some(NOW + 1000), parent.id),
        3,
        NOW,
    );
    let narrower = fields(&["sites:write"], None);
    let written = written_with(&db, &alice, "p", &narrower, NOW + 500, false);
    // Both exceed the parent; the one that had expired is deleted without being listed.
    assert_eq!(names(&written.revoked), [pair("alice", "young")]);
    assert_eq!(token_names(&db, &alice, NOW + 500), ["p"]);
    let rows: Vec<_> = security(&db).into_iter().skip(3).collect();
    let by = Some("user:1/session");
    assert_eq!(
        rows,
        [
            row(by, "token.updated", parent.id),
            row(by, "token.revoked", old.id),
            row(by, "token.revoked", young.id),
        ]
    );
}

#[test]
fn narrowing_leaves_the_grandchildren_of_a_surviving_child_alone() {
    let (_dir, db) = db();
    let (alice, _parent) = parent_with_children(&db, None);
    // `p` loses `tokens:write` only: `read` and `write` (and their children) stay whole.
    let narrower = fields(&["sites:write"], None);
    let written = written_with(&db, &alice, "p", &narrower, NOW + 1, false);
    assert_eq!(written.revoked.len(), 2);
    assert!(live(&db, 12, NOW + 1) && live(&db, 13, NOW + 1));
    assert!(!live(&db, 14, NOW + 1));
}

#[test]
fn revoking_all_tokens_of_an_account_takes_what_they_made_for_others() {
    let (_dir, db) = db();
    let family = family(&db);
    let _ = put(
        &db,
        &family.bob,
        "bobs",
        &fields(&["sites:read"], None),
        6,
        NOW,
    );
    let expiring = fields(&[], Some(NOW + 5));
    let (_, _, short) = put(&db, &family.alice, "short", &expiring, 7, NOW);
    // A dry run lists and changes nothing.
    let dry = db
        .revoke_all_tokens(family.alice.id, &ctx_as(NOW + 10, "user:1/session", true))
        .unwrap();
    let TokenRevokeAll::Revoked(would) = dry else {
        panic!("{dry:?}")
    };
    assert_eq!(would.len(), 5);
    assert_eq!(db.all_tokens(NOW + 10).unwrap().len(), 6);
    let real = db
        .revoke_all_tokens(family.alice.id, &ctx_as(NOW + 10, "user:1/session", false))
        .unwrap();
    let TokenRevokeAll::Revoked(revoked) = real else {
        panic!("{real:?}")
    };
    // The live ones, by owner and name: alice's four (the expired one is not listed) and bob's
    // token that alice's root made; bob's own token stays.
    assert_eq!(
        names(&revoked),
        [
            pair("alice", "child"),
            pair("alice", "grandchild"),
            pair("alice", "loner"),
            pair("alice", "root"),
            pair("bob", "other"),
        ]
    );
    assert_eq!(
        names(&db.all_tokens(NOW + 10).unwrap()),
        [pair("bob", "bobs")]
    );
    assert!(
        db.tokens_of(family.alice.id, i64::MIN).unwrap().is_empty(),
        "no row is left"
    );
    // Every row went, the expired one included, each with an audit row by the actor.
    let rows = security(&db);
    let revoked_rows: Vec<_> = rows
        .iter()
        .filter(|entry| entry.1 == "token.revoked")
        .collect();
    assert_eq!(revoked_rows.len(), 6);
    assert!(
        revoked_rows
            .iter()
            .all(|entry| entry.0.as_deref() == Some("user:1/session"))
    );
    assert!(
        revoked_rows
            .iter()
            .any(|entry| entry.3 == short.id.to_string())
    );
    // Nothing left to revoke: an empty list, and an unknown account is an outcome.
    assert_eq!(
        db.revoke_all_tokens(family.alice.id, &ctx(NOW + 11, false))
            .unwrap(),
        TokenRevokeAll::Revoked(vec![])
    );
    assert_eq!(
        db.revoke_all_tokens(9999, &ctx(NOW + 11, false)).unwrap(),
        TokenRevokeAll::UnknownOwner
    );
}

#[test]
fn logging_out_everywhere_can_take_the_tokens_along() {
    let (_dir, db) = db();
    let alice = person(&db, "alice", Role::User);
    let bob = person(&db, "bob", Role::User);
    let session = |user: i64, byte: u8| crate::NewSession {
        user_id: user,
        token_hash: [byte; 32].into(),
        csrf_hash: [byte.saturating_add(1); 32].into(),
        replaces: None,
        max_per_user: None,
    };
    let timeouts = stuffcloud_core::session::Timeouts::default();
    let _ = db
        .create_session(&session(alice.id, 50), &timeouts, NOW)
        .unwrap();
    let _ = db
        .create_session(&session(alice.id, 60), &timeouts, NOW)
        .unwrap();
    let _ = db
        .create_session(&session(bob.id, 70), &timeouts, NOW)
        .unwrap();
    let _ = put(&db, &alice, "ci", &fields(&["sites:read"], None), 1, NOW);
    let _ = put(&db, &bob, "bobs", &fields(&["sites:read"], None), 2, NOW);
    let along = Along {
        tokens: true,
        edit_links: false,
    };
    let who = (Some("user:1"), Some("user:1/session"));
    let ended = db
        .sign_out_everywhere(alice.id, along, who, NOW + 1)
        .unwrap();
    assert_eq!((ended.sessions, ended.edit_links), (2, 0));
    assert_eq!(names(&ended.tokens), [pair("alice", "ci")]);
    assert_eq!(db.session_count(alice.id).unwrap(), 0);
    assert_eq!(db.session_count(bob.id).unwrap(), 1);
    assert!(!live(&db, 1, NOW + 1));
    assert!(live(&db, 2, NOW + 1), "another account's token stays");
    let rows: Vec<(Option<String>, String)> = db
        .audit_log()
        .unwrap()
        .into_iter()
        .filter(|entry| entry.action == "session.ended_all" || entry.action == "token.revoked")
        .map(|entry| (entry.actor, entry.action))
        .collect();
    assert_eq!(
        rows,
        [
            (Some("user:1".to_owned()), "session.ended_all".to_owned()),
            (
                Some("user:1/session".to_owned()),
                "token.revoked".to_owned()
            ),
        ]
    );
    // Without sessions or tokens it still answers.
    assert_eq!(
        db.sign_out_everywhere(alice.id, along, (None, None), NOW + 2)
            .unwrap(),
        SignedOut {
            sessions: 0,
            tokens: vec![],
            edit_links: 0,
        }
    );
}

#[test]
fn deleting_a_service_account_takes_what_its_tokens_made_for_others() {
    let (_dir, db) = db();
    let robot = login("robot");
    let none = Preconditions::default();
    let (_, _, account) = service_written(
        db.put_service_account(&robot, Role::Admin, &none, &ctx(NOW, false))
            .unwrap(),
    );
    let alice = person(&db, "alice", Role::User);
    let own = fields(&["sites:write"], None);
    let (_, _, parent) = put(&db, &account, "deploy", &own, 1, NOW);
    let (_, _, minted) = put(
        &db,
        &alice,
        "minted",
        &fields_by(&db, &["sites:read"], None, parent.id),
        2,
        NOW,
    );
    let _ = put(&db, &alice, "own", &fields(&["sites:read"], None), 3, NOW);
    let _ = db
        .delete_service_account(
            &robot,
            &none,
            SiteFiles::Go,
            &ctx_as(NOW + 1, "user:1/session", false),
        )
        .unwrap();
    assert!(!live(&db, 1, NOW + 1));
    assert!(
        !live(&db, 2, NOW + 1),
        "what the robot's token made is gone"
    );
    assert!(live(&db, 3, NOW + 1));
    let revoked: Vec<_> = security(&db)
        .into_iter()
        .filter(|entry| entry.1 == "token.revoked")
        .collect();
    // By owner login and name: alice's token before the robot's.
    let by = Some("user:1/session");
    assert_eq!(
        revoked,
        [
            row(by, "token.revoked", minted.id),
            row(by, "token.revoked", parent.id),
        ]
    );
}

#[test]
fn an_expired_token_takes_what_it_made_when_it_is_dropped() {
    let (_dir, db) = db();
    let alice = person(&db, "alice", Role::User);
    let short = fields(&["sites:write"], Some(NOW + 10));
    let (_, _, parent) = put(&db, &alice, "p", &short, 1, NOW);
    let (_, _, child) = put(
        &db,
        &alice,
        "c",
        &fields_by(&db, &["sites:read"], Some(NOW + 10), parent.id),
        2,
        NOW,
    );
    // Writing the name of the expired parent drops it, and its child with it, each audited.
    let renewed = fields(&["sites:write"], None);
    let (change, previous, _) = put(&db, &alice, "p", &renewed, 3, NOW + 20);
    assert_eq!((change, previous), (Change::Created, None));
    assert_eq!(db.token(alice.id, "c", NOW + 20).unwrap(), None);
    let expired: Vec<_> = security(&db)
        .into_iter()
        .filter(|entry| entry.1 == "token.expired")
        .collect();
    assert_eq!(
        expired,
        [
            row(None, "token.expired", parent.id),
            row(None, "token.expired", child.id)
        ]
    );
}

#[test]
fn purging_an_expired_token_takes_what_it_made_each_audited() {
    let (_dir, db) = db();
    let alice = person(&db, "alice", Role::User);
    let (_, _, parent) = put(
        &db,
        &alice,
        "p",
        &fields(&["sites:write"], Some(NOW + 10)),
        1,
        NOW,
    );
    // Expired with its issuer: it is listed by the purge itself and must not be counted twice.
    let (_, _, early) = put(
        &db,
        &alice,
        "early",
        &fields_by(&db, &["sites:read"], Some(NOW + 5), parent.id),
        2,
        NOW,
    );
    // Its expiry was lifted after it was made (a session's change, which the issuer's limit
    // does not bind): it outlives its issuer on paper, but not in the database, whose cascade
    // would delete it without a trace. It goes with the issuer, audited, and so does what it
    // made.
    let (_, _, lifted) = put(
        &db,
        &alice,
        "lifted",
        &fields_by(&db, &["sites:read"], Some(NOW + 5), parent.id),
        3,
        NOW,
    );
    let (_, _, _) = put(
        &db,
        &alice,
        "lifted",
        &fields(&["sites:read"], None),
        3,
        NOW + 1,
    );
    let (_, _, grandchild) = put(
        &db,
        &alice,
        "grandchild",
        &fields_by(&db, &["sites:read"], None, lifted.id),
        4,
        NOW + 1,
    );
    let (_, _, unrelated) = put(
        &db,
        &alice,
        "unrelated",
        &fields(&["sites:read"], None),
        5,
        NOW,
    );
    // Before the issuer's expiry nothing goes but what has expired itself.
    assert_eq!(db.purge_expired_api_tokens(NOW + 9).unwrap(), 1);
    assert_eq!(db.purge_expired_api_tokens(NOW + 10).unwrap(), 3);
    assert_eq!(db.purge_expired_api_tokens(NOW + 10).unwrap(), 0);
    assert_eq!(
        db.tokens_of(alice.id, NOW + 10)
            .unwrap()
            .iter()
            .map(|token| token.id)
            .collect::<Vec<_>>(),
        [unrelated.id]
    );
    let mut expired: Vec<_> = security(&db)
        .into_iter()
        .filter(|entry| entry.1 == "token.expired")
        .collect();
    expired.sort();
    let mut wanted = vec![
        row(None, "token.expired", parent.id),
        row(None, "token.expired", early.id),
        row(None, "token.expired", lifted.id),
        row(None, "token.expired", grandchild.id),
    ];
    wanted.sort();
    assert_eq!(
        expired, wanted,
        "each token once, none by the cascade alone"
    );
}

/// #357: "not found" deleted the expired token together with a child whose expiry was lifted, which
/// still worked and was in no answer. Now it changes nothing, and the expired token is no more
/// alive for that: refused, in no list, its name free, its place too.
#[test]
fn not_finding_an_expired_token_changes_nothing() {
    let (_dir, db) = db();
    let alice = person(&db, "alice", Role::User);
    let (_, _, parent) = put(
        &db,
        &alice,
        "p",
        &fields(&["sites:read"], Some(NOW + 10)),
        1,
        NOW,
    );
    let _ = put(
        &db,
        &alice,
        "c",
        &fields_by(&db, &["sites:read"], Some(NOW + 5), parent.id),
        2,
        NOW,
    );
    let _ = put(&db, &alice, "c", &fields(&["sites:read"], None), 2, NOW + 1);
    let now = NOW + 10;
    assert!(live(&db, 2, now));
    let before = security(&db);
    for dry_run in [true, false] {
        assert_eq!(
            revoke(&db, &alice, "p", now, dry_run),
            TokenRevoke::NotFound
        );
        let rotated = db
            .rotate_token(
                alice.id,
                "p",
                &secret(3),
                None,
                &Preconditions::default(),
                &ctx(now, dry_run),
            )
            .unwrap();
        assert!(matches!(rotated, TokenRotate::NotFound));
        assert!(live(&db, 2, now), "dry run: {dry_run}");
        assert_eq!(security(&db), before);
    }
    let found = |byte: u8| db.find_token(&secret(byte).hash, now).unwrap();
    assert_eq!(found(1), TokenLookup::Expired);
    assert_eq!(found(3), TokenLookup::Unknown);
    assert_eq!(db.token(alice.id, "p", now).unwrap(), None);
    assert_eq!(token_names(&db, &alice, now), ["c"]);
    // The next create of the name takes it, and says what goes with the expired one.
    let written = written_with(&db, &alice, "p", &fields(&["sites:read"], None), now, false);
    assert_eq!(written.change, Change::Created);
    assert_eq!(names(&written.revoked), [pair("alice", "c")]);
    assert_eq!(token_names(&db, &alice, now), ["p"]);
}

/// #357: a use recorded while the clock ran ahead is put right at the next one, once.
#[test]
fn a_last_use_from_the_future_is_put_right_once() {
    let (_dir, db) = db();
    let alice = person(&db, "alice", Role::User);
    let _ = put(&db, &alice, "ci", &fields(&[], None), 1, NOW);
    let used = |now: i64| {
        let TokenLookup::Active(token) = db.find_token(&secret(1).hash, now).unwrap() else {
            panic!("not active")
        };
        token.last_used_at
    };
    let ahead = NOW + 1_000_000;
    assert_eq!(used(ahead), Some(ahead));
    // As far ahead as the interval: left alone.
    assert_eq!(used(ahead - TOUCH_INTERVAL_MS), Some(ahead));
    let corrected = ahead - TOUCH_INTERVAL_MS - 1;
    assert_eq!(used(corrected), Some(corrected));
    assert_eq!(used(corrected + 1), Some(corrected));
}

/// #348: a create deletes the account's expired tokens, and with each what it made. A child whose
/// expiry was lifted still worked, so the answer (and a dry run) names it.
#[test]
fn a_create_lists_the_live_tokens_that_go_with_an_expired_one() {
    let (_dir, db) = db();
    let alice = person(&db, "alice", Role::User);
    for (parent, child, byte) in [("p1", "lifted-1", 1_u8), ("p2", "lifted-2", 11)] {
        let (_, _, made) = put(
            &db,
            &alice,
            parent,
            &fields(&["sites:read"], Some(NOW + 10)),
            byte,
            NOW,
        );
        for (name, next) in [(child, 1), ("early", 2)] {
            let _ = put(
                &db,
                &alice,
                &format!("{name}-{parent}"),
                &fields_by(&db, &["sites:read"], Some(NOW + 5), made.id),
                byte.saturating_add(next),
                NOW,
            );
        }
        let _ = put(
            &db,
            &alice,
            &format!("{child}-{parent}"),
            &fields(&["sites:read"], None),
            byte,
            NOW + 1,
        );
    }
    let create = |name: &str, byte: u8, dry_run: bool| {
        let outcome = db
            .put_token(
                alice.id,
                name,
                &fields(&["sites:read"], None),
                &secret(byte),
                &Preconditions::default(),
                &ctx(NOW + 10, dry_run),
            )
            .unwrap();
        let TokenWrite::Written(written) = outcome else {
            panic!("{outcome:?}")
        };
        assert_eq!(written.change, Change::Created);
        names(&written.revoked)
    };
    // The name of an expired token is taken again: that one goes first, then the other. The
    // children that have expired too were in no list before, so they are in none now.
    let lost = [pair("alice", "lifted-1-p1"), pair("alice", "lifted-2-p2")];
    assert!(live(&db, 2, NOW + 10) && live(&db, 12, NOW + 10));
    assert_eq!(create("p1", 21, true), lost);
    assert!(live(&db, 2, NOW + 10) && live(&db, 12, NOW + 10));
    // A new name finds both among the account's expired tokens.
    assert_eq!(create("new", 21, true), lost);
    assert_eq!(create("p1", 21, false), lost);
    assert!(!live(&db, 2, NOW + 10) && !live(&db, 12, NOW + 10));
    // Nothing is left to go with the next one.
    assert_eq!(create("new", 22, false), []);
}

/// For each token: whether it survives revoking `target`, i.e. whether its chain of issuers
/// does not reach `target`.
fn survivors_after_revoking(issuers: &[Option<usize>], target: usize) -> Vec<bool> {
    (0..issuers.len())
        .map(|start| {
            let mut at = Some(start);
            let mut steps = 0_usize;
            while let Some(index) = at {
                if index == target {
                    return false;
                }
                steps = steps.saturating_add(1);
                if steps > issuers.len() {
                    break;
                }
                at = issuers.get(index).copied().flatten();
            }
            true
        })
        .collect()
}

crate::tests::database_proptest! {
    #![cases(24)]

    /// Whatever the shape of the forest and whichever token is revoked, exactly the token and
    /// its descendants go: no live token has a revoked ancestor, and every live token's issuer
    /// is live.
    #[test]
    fn no_live_descendant_of_a_revoked_token_remains(
        picks in proptest::collection::vec(proptest::prelude::any::<proptest::sample::Index>(), 1..12),
        roots in proptest::collection::vec(proptest::prelude::any::<bool>(), 1..12),
        target in proptest::prelude::any::<proptest::sample::Index>(),
    ) {
        let (_dir, db) = db();
        let alice = person(&db, "alice", Role::Admin);
        let count = picks.len();
        let mut ids: Vec<i64> = Vec::new();
        let mut issuers: Vec<Option<usize>> = Vec::new();
        for (index, pick) in picks.iter().enumerate() {
            // The first token has no issuer; later ones are made by an earlier token or by
            // nobody.
            let made_by = if index == 0 || roots.get(index).copied().unwrap_or(true) {
                None
            } else {
                Some(pick.index(index))
            };
            let with = TokenFields {
                issued_by: made_by
                    .and_then(|parent| ids.get(parent).copied())
                    .map(|id| acting(&db, id)),
                ..fields(&["sites:read"], None)
            };
            let byte = u8::try_from(index).unwrap().saturating_add(1);
            let (_, _, created) = put(&db, &alice, &format!("t{index}"), &with, byte, NOW);
            ids.push(created.id);
            issuers.push(made_by);
        }
        let target = target.index(count);
        let survives = survivors_after_revoking(&issuers, target);
        let revoked = db
            .revoke_token(
                alice.id,
                &format!("t{target}"),
                &Preconditions::default(),
                &ctx(NOW + 1, false),
            )
            .unwrap();
        let was_revoked = matches!(revoked, TokenRevoke::Revoked { .. });
        proptest::prop_assert!(was_revoked);
        let live_tokens: Vec<ApiToken> = db.tokens_of(alice.id, NOW + 1).unwrap();
        for (index, id) in ids.iter().enumerate() {
            let present = live_tokens.iter().any(|token| token.id == *id);
            proptest::prop_assert_eq!(present, survives.get(index).copied().unwrap_or(false), "t{}", index);
        }
        for token in &live_tokens {
            if let Some(issuer) = token.issued_by {
                proptest::prop_assert!(live_tokens.iter().any(|other| other.id == issuer));
            }
        }
    }
}

// ----- A token changes and rotates only itself and what it made (#317) -----

/// A rotation of `owner`'s token `name` to the secret `byte`, sent by the token `by` (with its
/// current secret) or by a session (`None`).
fn rotate_by(
    db: &Database,
    owner: &User,
    name: &str,
    by: Option<i64>,
    byte: u8,
    now: i64,
) -> TokenRotate {
    let sender = by.map(|id| acting(db, id));
    db.rotate_token(
        owner.id,
        name,
        &secret(byte),
        sender.as_ref(),
        &Preconditions::default(),
        &ctx_as(now, "user:1/token:1", false),
    )
    .unwrap()
}

/// A write of `owner`'s token `name` with `with`, sent by the token in `with`.
fn put_by(
    db: &Database,
    owner: &User,
    name: &str,
    with: &TokenFields,
    byte: u8,
    now: i64,
) -> TokenWrite {
    db.put_token(
        owner.id,
        name,
        with,
        &secret(byte),
        &Preconditions::default(),
        &ctx_as(now, "user:1/token:1", false),
    )
    .unwrap()
}

/// The prefix of a live token by owner and name.
fn prefix_of(db: &Database, owner: &User, name: &str, now: i64) -> String {
    db.token(owner.id, name, now).unwrap().unwrap().prefix
}

/// Regression of #317: a token rotated its own parent and any token of its account that lay
/// within it, got their secrets, and so escaped the cascading revocation of #299.
#[test]
fn a_token_rotates_only_itself_and_what_it_made() {
    let (_dir, db) = db();
    let family = family(&db);
    // A token of alice that nobody made, within the child: the child may not rotate it.
    let (_, _, peer) = put(
        &db,
        &family.alice,
        "peer",
        &fields(&["sites:read"], None),
        6,
        NOW,
    );
    let before = security(&db).len();
    for (owner, name) in [
        (&family.alice, "peer"),
        (&family.alice, "root"),
        (&family.alice, "loner"),
        (&family.bob, "other"),
    ] {
        assert_eq!(
            rotate_by(&db, owner, name, Some(family.child.id), 20, NOW + 1),
            TokenRotate::ForeignToken,
            "{name}"
        );
    }
    // Nothing changed: every old secret works, no audit row was written.
    for byte in 1..=6 {
        assert!(live(&db, byte, NOW + 1), "{byte}");
    }
    assert!(!live(&db, 20, NOW + 1));
    assert_eq!(security(&db).len(), before);
    assert_eq!(peer.prefix, prefix_of(&db, &family.alice, "peer", NOW + 1));
    // A token rotates what it made through others, also of another account.
    let TokenRotate::Rotated { token, revoked } = rotate_by(
        &db,
        &family.alice,
        "grandchild",
        Some(family.root.id),
        21,
        NOW + 2,
    ) else {
        panic!("not rotated")
    };
    assert_eq!(token.id, family.grandchild.id);
    assert!(revoked.is_empty(), "nothing else is revoked");
    assert!(live(&db, 21, NOW + 2) && !live(&db, 3, NOW + 2));
    let TokenRotate::Rotated { token, .. } =
        rotate_by(&db, &family.bob, "other", Some(family.root.id), 22, NOW + 3)
    else {
        panic!("not rotated")
    };
    assert_eq!(token.id, family.other.id);
    // And itself, which takes what it made.
    let TokenRotate::Rotated { token, revoked } = rotate_by(
        &db,
        &family.alice,
        "child",
        Some(family.child.id),
        23,
        NOW + 4,
    ) else {
        panic!("not rotated")
    };
    assert_eq!(token.id, family.child.id);
    assert_eq!(names(&revoked), [pair("alice", "grandchild")]);
    // A session is not bound by any of it.
    assert!(matches!(
        rotate_by(&db, &family.alice, "peer", None, 24, NOW + 5),
        TokenRotate::Rotated { .. }
    ));
}

/// Regression of #317: the update branch of `PUT` let a token change (even widen, up to its own
/// rights) a token it did not make.
#[test]
fn a_token_changes_only_itself_and_what_it_made() {
    let (_dir, db) = db();
    let family = family(&db);
    let (_, _, peer) = put(
        &db,
        &family.alice,
        "peer",
        &fields(&["sites:read"], None),
        6,
        NOW,
    );
    let before = security(&db).len();
    // Wider, the same or narrower: a token outside its subtree is refused, whatever the change.
    for scope in ["sites:write", "sites:read"] {
        assert_eq!(
            put_by(
                &db,
                &family.alice,
                "peer",
                &fields_by(&db, &[scope], None, family.child.id),
                30,
                NOW + 1
            ),
            TokenWrite::ForeignToken,
            "{scope}"
        );
    }
    assert_eq!(
        put_by(
            &db,
            &family.alice,
            "root",
            &fields_by(&db, &["sites:read"], None, family.child.id),
            30,
            NOW + 1
        ),
        TokenWrite::ForeignToken
    );
    // A failed precondition does not tell a foreign token anything first.
    assert_eq!(
        db.put_token(
            family.alice.id,
            "peer",
            &fields_by(&db, &["sites:read"], None, family.child.id),
            &secret(30),
            &if_match("0123"),
            &ctx(NOW + 1, false)
        )
        .unwrap(),
        TokenWrite::ForeignToken
    );
    assert_eq!(
        db.token(family.alice.id, "peer", NOW + 1).unwrap(),
        Some(peer)
    );
    assert_eq!(
        db.token(family.alice.id, "root", NOW + 1).unwrap(),
        Some(family.root.clone())
    );
    assert_eq!(security(&db).len(), before);
    // Its descendants, also of another account, and itself: changed.
    for (owner, name, scope, by) in [
        (&family.alice, "grandchild", "sites:write", family.root.id),
        (&family.bob, "other", "sites:read", family.root.id),
        (&family.alice, "child", "sites:read", family.child.id),
    ] {
        let TokenWrite::Written(written) = put_by(
            &db,
            owner,
            name,
            &fields_by(&db, &[scope], None, by),
            31,
            NOW + 2,
        ) else {
            panic!("{name}")
        };
        assert_eq!(written.change, Change::Updated, "{name}");
    }
    // A new name is a create, whoever else holds tokens.
    let TokenWrite::Written(written) = put_by(
        &db,
        &family.alice,
        "fresh",
        &fields_by(&db, &["sites:read"], None, family.child.id),
        32,
        NOW + 3,
    ) else {
        panic!("not written")
    };
    assert_eq!(written.change, Change::Created);
    assert_eq!(written.current.issued_by, Some(family.child.id));
}

/// #317: a request whose token was rotated, revoked or has expired while it ran does nothing,
/// even though the token's row (or its id) is still there.
#[test]
fn a_token_that_lost_its_secret_or_expired_writes_nothing() {
    let (_dir, db) = db();
    let alice = person(&db, "alice", Role::User);
    let wide = fields(&["sites:write", "tokens:write"], Some(NOW + 10));
    let (_, _, parent) = put(&db, &alice, "p", &wide, 1, NOW);
    let (_, _, other) = put(&db, &alice, "o", &wide, 2, NOW);
    let old = acting(&db, parent.id);
    let as_old = TokenFields {
        issued_by: Some(old),
        ..fields(&["sites:read"], Some(NOW + 9))
    };
    // The secret of another token with the parent's id, or the id of another token with the
    // parent's secret: neither is the parent.
    for wrong in [
        ActingToken {
            id: parent.id,
            hash: secret(2).hash,
        },
        ActingToken {
            id: other.id,
            hash: old.hash,
        },
    ] {
        let with = TokenFields {
            issued_by: Some(wrong),
            ..as_old.clone()
        };
        assert_eq!(
            put_by(&db, &alice, "c", &with, 3, NOW),
            TokenWrite::IssuerGone
        );
        assert_eq!(
            db.rotate_token(
                alice.id,
                "p",
                &secret(3),
                Some(&wrong),
                &Preconditions::default(),
                &ctx(NOW, false)
            )
            .unwrap(),
            TokenRotate::IssuerGone
        );
    }
    // Live until the millisecond before its expiry, gone from it on.
    assert!(matches!(
        put_by(&db, &alice, "c", &as_old, 3, NOW + 9),
        TokenWrite::Written(_)
    ));
    assert_eq!(
        put_by(&db, &alice, "c", &as_old, 3, NOW + 10),
        TokenWrite::IssuerGone
    );
    assert_eq!(
        db.rotate_token(
            alice.id,
            "c",
            &secret(4),
            Some(&old),
            &Preconditions::default(),
            &ctx(NOW + 10, false)
        )
        .unwrap(),
        TokenRotate::IssuerGone
    );
}

/// #317: a token rotated by a session while its request ran: the old secret neither makes,
/// changes nor rotates anything; the new one does.
#[test]
fn a_rotated_token_writes_nothing_with_its_old_secret() {
    let (_dir, db) = db();
    let alice = person(&db, "alice", Role::User);
    let wide = fields(&["sites:write", "tokens:write"], None);
    let (_, _, parent) = put(&db, &alice, "p", &wide, 1, NOW);
    let old = acting(&db, parent.id);
    let TokenRotate::Rotated { .. } = rotate_by(&db, &alice, "p", None, 5, NOW + 2) else {
        panic!("not rotated")
    };
    let stale = TokenFields {
        issued_by: Some(old),
        ..fields(&["sites:read"], None)
    };
    for name in ["late", "p"] {
        assert_eq!(
            put_by(&db, &alice, name, &stale, 6, NOW + 3),
            TokenWrite::IssuerGone,
            "{name}"
        );
    }
    assert_eq!(
        db.rotate_token(
            alice.id,
            "p",
            &secret(6),
            Some(&old),
            &Preconditions::default(),
            &ctx(NOW + 3, false)
        )
        .unwrap(),
        TokenRotate::IssuerGone
    );
    assert!(live(&db, 5, NOW + 3));
    assert_eq!(db.token(alice.id, "late", NOW + 3).unwrap(), None);
    // The new secret works.
    assert!(matches!(
        rotate_by(&db, &alice, "p", Some(parent.id), 7, NOW + 4),
        TokenRotate::Rotated { .. }
    ));
}

/// #317: a token narrowed while its request ran grants only what it holds now, and rotates only
/// what lies within it now.
#[test]
fn a_narrowed_token_writes_only_within_what_it_holds_now() {
    let (_dir, db) = db();
    let alice = person(&db, "alice", Role::User);
    let (_, _, parent) = put(
        &db,
        &alice,
        "p",
        &fields(&["sites:write", "tokens:write"], Some(NOW + 100)),
        1,
        NOW,
    );
    let by =
        |scopes: &[&str], expires_at: Option<i64>| fields_by(&db, scopes, expires_at, parent.id);
    // Within it to the millisecond, then one beyond.
    assert!(matches!(
        put_by(
            &db,
            &alice,
            "c",
            &by(&["sites:read"], Some(NOW + 100)),
            2,
            NOW
        ),
        TokenWrite::Written(_)
    ));
    assert_eq!(
        put_by(
            &db,
            &alice,
            "c",
            &by(&["sites:read"], Some(NOW + 101)),
            2,
            NOW
        ),
        TokenWrite::BeyondIssuer
    );
    assert_eq!(
        put_by(&db, &alice, "c", &by(&["sites:read"], None), 2, NOW),
        TokenWrite::BeyondIssuer
    );
    // A session narrows the parent to `tokens:write` while a request of it runs.
    let (_, _, _) = put(
        &db,
        &alice,
        "p",
        &fields(&["tokens:write"], Some(NOW + 100)),
        1,
        NOW + 1,
    );
    assert_eq!(
        db.token(alice.id, "c", NOW + 1).unwrap(),
        None,
        "the cascade of #299 took the child"
    );
    assert_eq!(
        put_by(
            &db,
            &alice,
            "d",
            &by(&["sites:read"], Some(NOW + 50)),
            3,
            NOW + 1
        ),
        TokenWrite::BeyondIssuer
    );
    let TokenWrite::Written(written) = put_by(
        &db,
        &alice,
        "d",
        &by(&["tokens:read"], Some(NOW + 50)),
        3,
        NOW + 1,
    ) else {
        panic!("not written")
    };
    assert_eq!(written.change, Change::Created);
    assert_eq!(
        put_by(
            &db,
            &alice,
            "d",
            &by(&["tokens:write", "sites:read"], Some(NOW + 50)),
            3,
            NOW + 1
        ),
        TokenWrite::BeyondIssuer
    );
}

/// #317: a token rotates only the tokens it made that lie within it as it is now: one that a
/// session widened beyond it stays as it is.
#[test]
fn a_token_rotates_only_what_lies_within_it_now() {
    let (_dir, db) = db();
    let alice = person(&db, "alice", Role::User);
    let (_, _, parent) = put(
        &db,
        &alice,
        "p",
        &fields(&["tokens:write"], Some(NOW + 100)),
        1,
        NOW,
    );
    let (_, _, _) = put(
        &db,
        &alice,
        "d",
        &fields_by(&db, &["tokens:read"], Some(NOW + 50), parent.id),
        3,
        NOW,
    );
    // A session widens the child beyond the parent: the parent may no longer rotate it.
    let (_, _, _) = put(
        &db,
        &alice,
        "d",
        &fields(&["sites:write"], Some(NOW + 50)),
        3,
        NOW + 2,
    );
    assert_eq!(
        rotate_by(&db, &alice, "d", Some(parent.id), 4, NOW + 3),
        TokenRotate::BeyondIssuer
    );
    assert!(live(&db, 3, NOW + 3));
    let (_, _, _) = put(
        &db,
        &alice,
        "d",
        &fields(&["tokens:read"], Some(NOW + 50)),
        3,
        NOW + 4,
    );
    assert!(matches!(
        rotate_by(&db, &alice, "d", Some(parent.id), 4, NOW + 5),
        TokenRotate::Rotated { .. }
    ));
    assert!(live(&db, 4, NOW + 5) && !live(&db, 3, NOW + 5));
}

crate::tests::database_proptest! {
    #![cases(24)]

    /// Whatever the shape of the forest, a token gets the secret of (rotates) or changes another
    /// token exactly when that token is itself or descends from it (#317); otherwise nothing
    /// changes.
    #[test]
    fn no_token_reaches_outside_its_own_subtree(
        picks in proptest::collection::vec(proptest::prelude::any::<proptest::sample::Index>(), 1..12),
        roots in proptest::collection::vec(proptest::prelude::any::<bool>(), 1..12),
        sender in proptest::prelude::any::<proptest::sample::Index>(),
        target in proptest::prelude::any::<proptest::sample::Index>(),
    ) {
        let (_dir, db) = db();
        let alice = person(&db, "alice", Role::Admin);
        let count = picks.len();
        let mut ids: Vec<i64> = Vec::new();
        let mut issuers: Vec<Option<usize>> = Vec::new();
        for (index, pick) in picks.iter().enumerate() {
            let made_by = if index == 0 || roots.get(index).copied().unwrap_or(true) {
                None
            } else {
                Some(pick.index(index))
            };
            let with = TokenFields {
                issued_by: made_by
                    .and_then(|parent| ids.get(parent).copied())
                    .map(|id| acting(&db, id)),
                ..fields(&["tokens:write"], None)
            };
            let byte = u8::try_from(index).unwrap().saturating_add(1);
            let (_, _, created) = put(&db, &alice, &format!("t{index}"), &with, byte, NOW);
            ids.push(created.id);
            issuers.push(made_by);
        }
        let sender = sender.index(count);
        let target = target.index(count);
        // The target descends from the sender when its chain of issuers reaches it.
        let reaches = !survivors_after_revoking(&issuers, sender)
            .get(target)
            .copied()
            .unwrap_or(true);
        let name = format!("t{target}");
        let target_byte = u8::try_from(target).unwrap().saturating_add(1);
        let change = put_by(
            &db,
            &alice,
            &name,
            &fields_by(&db, &["tokens:read"], None, ids[sender]),
            200,
            NOW + 1,
        );
        proptest::prop_assert_eq!(matches!(change, TokenWrite::Written(_)), reaches);
        if !reaches {
            proptest::prop_assert_eq!(change, TokenWrite::ForeignToken);
        }
        let rotated = rotate_by(&db, &alice, &name, Some(ids[sender]), 201, NOW + 2);
        proptest::prop_assert_eq!(matches!(rotated, TokenRotate::Rotated { .. }), reaches);
        proptest::prop_assert_eq!(live(&db, 201, NOW + 2), reaches);
        proptest::prop_assert_eq!(live(&db, target_byte, NOW + 2), !reaches);
        if !reaches {
            proptest::prop_assert_eq!(rotated, TokenRotate::ForeignToken);
        }
    }
}

// ----- What a token may do is its scopes within its owner's role now (#320) -----

/// Lowers the role of `user` in the stored row only, as a role change that lands between the
/// authentication of a request and its write looks to the write (without the cascade of
/// `set_role`, which would already have revoked what lies beyond).
fn lower_role_behind_the_back(db: &Database, user: &User, role: Role) {
    let _rows = db
        .lock()
        .unwrap()
        .execute(
            "UPDATE users SET role = ?1 WHERE id = ?2",
            params![role.as_str(), user.id],
        )
        .unwrap();
}

/// #320: `Grantor::of` takes the role at authentication; the write reads the acting token's
/// row with its owner's role in the same query, so a role lowered meanwhile grants nothing
/// beyond the new role, to a new token, a change or a rotation.
#[test]
fn a_token_grants_only_what_its_owner_may_do_now() {
    let (_dir, db) = db();
    let alice = person(&db, "alice", Role::Admin);
    let (_, _, parent) = put(
        &db,
        &alice,
        "p",
        &fields(&["admin:users:write", "tokens:write"], None),
        1,
        NOW,
    );
    let by = |scopes: &[&str]| fields_by(&db, scopes, None, parent.id);
    // While alice is an admin, the parent grants an admin scope.
    assert!(matches!(
        put_by(&db, &alice, "admin", &by(&["admin:users:read"]), 2, NOW),
        TokenWrite::Written(_)
    ));
    assert!(matches!(
        put_by(&db, &alice, "plain", &by(&["tokens:read"]), 3, NOW),
        TokenWrite::Written(_)
    ));
    lower_role_behind_the_back(&db, &alice, Role::User);
    // A new token, a change and a rotation beyond the role are refused, and nothing changes.
    assert_eq!(
        put_by(&db, &alice, "new", &by(&["admin:users:read"]), 4, NOW + 1),
        TokenWrite::BeyondIssuer
    );
    assert_eq!(db.token(alice.id, "new", NOW + 1).unwrap(), None);
    assert_eq!(
        put_by(
            &db,
            &alice,
            "plain",
            &by(&["tokens:read", "admin:users:read"]),
            3,
            NOW + 1
        ),
        TokenWrite::BeyondIssuer
    );
    assert_eq!(
        rotate_by(&db, &alice, "admin", Some(parent.id), 5, NOW + 1),
        TokenRotate::BeyondIssuer
    );
    assert!(live(&db, 2, NOW + 1) && !live(&db, 5, NOW + 1));
    // What lies within the role and the scopes still goes ahead (`write` brings `read`).
    assert!(matches!(
        put_by(&db, &alice, "new", &by(&["tokens:read"]), 4, NOW + 1),
        TokenWrite::Written(_)
    ));
    assert!(matches!(
        rotate_by(&db, &alice, "plain", Some(parent.id), 6, NOW + 1),
        TokenRotate::Rotated { .. }
    ));
    // A session (no acting token) is bound by the grant check before, not here.
    assert!(matches!(
        put(
            &db,
            &alice,
            "session-made",
            &fields(&["tokens:read"], None),
            7,
            NOW + 1
        ),
        (Change::Created, None, _)
    ));
}

/// A service account `robot` (admin) whose token `t` made `own` (robot, an admin scope),
/// `kept` (robot, no admin scope) and `foreign` (bob, an admin scope), which made `grand` (bob);
/// `loner` (bob) was made by a session. Secrets 1 to 6.
struct RobotTree {
    robot: User,
    bob: User,
    t: ApiToken,
    foreign: ApiToken,
}

fn robot_tree(db: &Database) -> RobotTree {
    let (_, _, robot) = service_written(
        db.put_service_account(
            &login("robot"),
            Role::Admin,
            &Preconditions::default(),
            &ctx(NOW, false),
        )
        .unwrap(),
    );
    let bob = person(db, "bob", Role::Admin);
    let wide = fields(&["admin:tokens:write", "tokens:write", "sites:write"], None);
    let (_, _, t) = put(db, &robot, "t", &wide, 1, NOW);
    let admin_read = fields_by(db, &["admin:tokens:read"], None, t.id);
    let _ = put(db, &robot, "own", &admin_read, 2, NOW);
    let _ = put(
        db,
        &robot,
        "kept",
        &fields_by(db, &["sites:write"], None, t.id),
        3,
        NOW,
    );
    let (_, _, foreign) = put(db, &bob, "foreign", &admin_read, 4, NOW);
    let _ = put(
        db,
        &bob,
        "grand",
        &fields_by(db, &["admin:tokens:read"], None, foreign.id),
        5,
        NOW,
    );
    let _ = put(
        db,
        &bob,
        "loner",
        &fields(&["admin:tokens:write"], None),
        6,
        NOW,
    );
    RobotTree {
        robot,
        bob,
        t,
        foreign,
    }
}

fn service_revoked(outcome: ServiceWrite) -> (Change, Vec<ApiToken>) {
    match outcome {
        ServiceWrite::Written {
            change, revoked, ..
        } => (change, revoked),
        // No value of the outcome in the message: it holds account data (CodeQL
        // rust/cleartext-logging).
        _ => panic!("the service account was not written"),
    }
}

/// #320: lowering a service account's role narrows every token of it: what they made beyond
/// what they may do under the new role goes, with what that made, also for other accounts, in
/// the same transaction, one audit row each. What lies within stays.
#[test]
fn lowering_a_service_accounts_role_narrows_what_its_tokens_made() {
    let (_dir, db) = db();
    let tree = robot_tree(&db);
    let gone = [
        pair("bob", "foreign"),
        pair("bob", "grand"),
        pair("robot", "own"),
    ];
    let none = Preconditions::default();
    // A dry run lists what would go and changes nothing.
    let (change, would) = service_revoked(
        db.put_service_account(
            &login("robot"),
            Role::User,
            &none,
            &ctx_as(NOW + 1, "user:9/session", true),
        )
        .unwrap(),
    );
    assert_eq!(change, Change::Updated);
    assert_eq!(names(&would), gone);
    assert!((1..=6).all(|byte| live(&db, byte, NOW + 1)));
    let rows_before = security(&db).len();
    let (change, revoked) = service_revoked(
        db.put_service_account(
            &login("robot"),
            Role::User,
            &none,
            &ctx_as(NOW + 2, "user:9/session", false),
        )
        .unwrap(),
    );
    assert_eq!(change, Change::Updated);
    assert_eq!(names(&revoked), gone);
    // The token itself, the child within the new role and bob's own token stay.
    assert_eq!(
        (1..=6)
            .map(|byte| live(&db, byte, NOW + 2))
            .collect::<Vec<_>>(),
        [true, false, true, false, false, true]
    );
    assert_eq!(
        db.token(tree.robot.id, "t", NOW + 2)
            .unwrap()
            .unwrap()
            .scopes,
        tree.t.scopes,
        "the stored scopes stay; the role bounds them"
    );
    let rows: Vec<_> = security(&db).into_iter().skip(rows_before).collect();
    assert_eq!(rows.len(), 3, "{rows:?}");
    assert!(rows.iter().all(|entry| entry.0.as_deref() == Some("user:9/session")
        && entry.1 == "token.revoked"));
    assert!(rows.contains(&row(
        Some("user:9/session"),
        "token.revoked",
        tree.foreign.id
    )));
    // The same role again, and a higher one, revoke nothing.
    let (change, revoked) = service_revoked(
        db.put_service_account(&login("robot"), Role::User, &none, &ctx(NOW + 3, false))
            .unwrap(),
    );
    assert_eq!((change, revoked), (Change::Unchanged, vec![]));
    let (change, revoked) = service_revoked(
        db.put_service_account(&login("robot"), Role::Admin, &none, &ctx(NOW + 4, false))
            .unwrap(),
    );
    assert_eq!((change, revoked), (Change::Updated, vec![]));
    assert_eq!(token_names(&db, &tree.bob, NOW + 4), ["loner"]);
}

/// #388: a person's own tokens beyond the new role go for good, with everything they made, so a later
/// promotion wakes none of them; what lies within the role stays, with what it made.
#[test]
fn lowering_a_persons_role_ends_its_tokens_beyond_the_role() {
    let (_dir, db) = db();
    let alice = person(&db, "alice", Role::Admin);
    let bob = person(&db, "bob", Role::Admin);
    let wide = &["admin:users:write", "tokens:write"][..];
    let (_, _, t) = put(&db, &alice, "t", &fields(wide, None), 1, NOW);
    let (_, _, own) = put(&db, &alice, "own", &fields(&["tokens:write"], None), 2, NOW);
    for (owner, name, byte, scopes, parent) in [
        (&bob, "admin", 3, "admin:users:read", t.id),
        (&bob, "plain", 4, "tokens:read", t.id),
        // Sorted after its parent, which takes it along: one audit row, not two.
        (&alice, "u", 5, "admin:users:read", t.id),
        (&bob, "kept", 6, "tokens:read", own.id),
    ] {
        let _ = put(
            &db,
            owner,
            name,
            &fields_by(&db, &[scopes], None, parent),
            byte,
            NOW,
        );
    }
    for (name, byte) in [("expired", 7), ("old", 9)] {
        let _ = put(&db, &alice, name, &fields(wide, Some(NOW + 1)), byte, NOW);
    }
    let _ = put(&db, &alice, "site", &fields(&["sites:write"], None), 8, NOW);
    let working = |now: i64| {
        (1..=9)
            .filter(|byte| live(&db, *byte, now))
            .collect::<Vec<_>>()
    };
    // The same role changes nothing.
    let _ = db.set_role(alice.id, Role::Admin, None, NOW).unwrap();
    assert_eq!(working(NOW), [1, 2, 3, 4, 5, 6, 7, 8, 9]);
    let ended = db
        .put_person(
            &login("alice"),
            stuffcloud_core::admin_account::AdminAccountSpec {
                role: Role::Moderator,
                state: stuffcloud_core::admin_account::AccountState::Active,
            },
            None,
            &Preconditions::default(),
            &ctx_as(NOW + 1, "user:9/session", false),
        )
        .unwrap();
    let crate::PersonWrite::Written { ended, .. } = ended else {
        panic!("the role was not changed");
    };
    assert_eq!(ended.tokens, 4, "without the expired ones");
    assert_eq!(working(NOW + 1), [2, 6, 8]);
    let revoked: Vec<_> = security(&db)
        .into_iter()
        .filter(|entry| entry.1 == "token.revoked")
        .collect();
    assert_eq!(revoked.len(), 6);
    assert!(
        revoked
            .iter()
            .all(|entry| entry.0.as_deref() == Some("user:9/session"))
    );
    // Raising the role again wakes nothing.
    let _ = db.set_role(alice.id, Role::Admin, None, NOW + 2).unwrap();
    assert_eq!(working(NOW + 2), [2, 6, 8]);
    assert_eq!(token_names(&db, &alice, NOW + 2), ["own", "site"]);
}

/// #388: a token that a demotion before this rule left asleep does not wake with the promotion, nor
/// does one with a scope this build does not know. The tokens of a service account sleep (#320).
#[test]
fn a_promotion_wakes_no_token() {
    let (_dir, db) = db();
    let alice = person(&db, "alice", Role::Admin);
    let _ = put(
        &db,
        &alice,
        "asleep",
        &fields(&["admin:users:read"], None),
        1,
        NOW,
    );
    let _ = put(
        &db,
        &alice,
        "within",
        &fields(&["sites:read"], None),
        2,
        NOW,
    );
    let (_, _, odd) = put(&db, &alice, "odd", &fields(&["sites:read"], None), 3, NOW);
    let _rows = db
        .lock()
        .unwrap()
        .execute(
            "UPDATE api_tokens SET scopes = scopes || ' future:scope' WHERE id = ?1",
            [odd.id],
        )
        .unwrap();
    lower_role_behind_the_back(&db, &alice, Role::User);
    let _ = db.set_role(alice.id, Role::Admin, None, NOW + 1).unwrap();
    assert_eq!(token_names(&db, &alice, NOW + 1), ["within"]);
}

crate::tests::database_proptest! {
    #![cases(24)]

    /// Whatever the shape of the forest across two accounts and whatever lower role the
    /// service account gets, a token survives exactly when no token on its chain of issuers
    /// was made by a token of the service account beyond what that token may do under the new
    /// role (#320): every live token lies within what its issuer may do now.
    #[test]
    fn a_lower_role_leaves_only_tokens_within_what_their_issuers_may_do(
        shape in proptest::collection::vec(
            (
                proptest::prelude::any::<proptest::sample::Index>(),
                proptest::prelude::any::<bool>(),
                proptest::prelude::any::<bool>(),
                0_u8..16,
            ),
            1..10,
        ),
        moderator in proptest::prelude::any::<bool>(),
    ) {
        const POOL: [&str; 4] =
            ["admin:tokens:write", "admin:users:read", "sites:write", "tokens:write"];
        let (_dir, db) = db();
        let (_, _, robot) = service_written(
            db.put_service_account(
                &login("robot"),
                Role::Admin,
                &Preconditions::default(),
                &ctx(NOW, false),
            )
            .unwrap(),
        );
        let bob = person(&db, "bob", Role::Admin);
        let mut ids: Vec<i64> = Vec::new();
        let mut parents: Vec<Option<usize>> = Vec::new();
        let mut of_robot: Vec<bool> = Vec::new();
        let mut scopes: Vec<Vec<&str>> = Vec::new();
        for (index, (pick, root, robots, mask)) in shape.iter().enumerate() {
            let parent = if index == 0 || *root { None } else { Some(pick.index(index)) };
            // A child gets a subset of its parent's scopes, a root one of the pool.
            let from: Vec<&str> = parent.map_or_else(|| POOL.to_vec(), |at| scopes[at].clone());
            let bits = [1_u8, 2, 4, 8];
            let mine: Vec<&str> = from
                .iter()
                .enumerate()
                .filter(|(bit, _)| (mask & bits[*bit]) != 0)
                .map(|(_, scope)| *scope)
                .collect();
            let with = TokenFields {
                issued_by: parent.map(|at| acting(&db, ids[at])),
                ..fields(&mine, None)
            };
            let owner = if *robots { &robot } else { &bob };
            let byte = u8::try_from(index).unwrap().saturating_add(1);
            let (_, _, created) = put(&db, owner, &format!("t{index}"), &with, byte, NOW);
            ids.push(created.id);
            parents.push(parent);
            of_robot.push(*robots);
            scopes.push(mine);
        }
        let role = if moderator { Role::Moderator } else { Role::User };
        let _ = db
            .put_service_account(&login("robot"), role, &Preconditions::default(), &ctx(NOW + 1, false))
            .unwrap();
        // The model, written without the store's helpers: a scope is allowed to an issuer of
        // the service account when the issuer's scopes cover it and the new role has it.
        let allowed = stuffcloud_core::policy::role_permissions(role);
        let mut gone: Vec<bool> = Vec::new();
        for (index, parent) in parents.iter().copied().enumerate() {
            let lost = parent.is_some_and(|at| {
                let issuer = Scopes::parse(scopes[at].iter().copied()).unwrap();
                gone[at]
                    || (of_robot[at]
                        && !scopes[index].iter().all(|scope| {
                            let wanted = stuffcloud_core::scope::Permission::parse(scope).unwrap();
                            issuer.covers(wanted) && allowed.contains(&wanted)
                        }))
            });
            gone.push(lost);
        }
        let alive = db.all_tokens(NOW + 1).unwrap();
        for (index, id) in ids.iter().enumerate() {
            let present = alive.iter().any(|token| token.id == *id);
            proptest::prop_assert_eq!(present, !gone[index], "t{}", index);
        }
    }
}

// ----- A revoked or rotated token takes its unredeemed invitations along (#320) -----

/// An invitation created by `actor` (the admin `admin_id` and the credential), the `n`th.
fn invite(db: &Database, admin_id: i64, actor: &str, n: u8) -> i64 {
    let hash = token_hash(&Token::from_bytes([n.saturating_add(100); 32]));
    match db
        .create_invitation(&hash, None, Some((admin_id, actor)), NOW + 3_600_000, NOW)
        .unwrap()
    {
        crate::accounts::InvitationOutcome::Created(invitation) => invitation.id,
        crate::accounts::InvitationOutcome::TooMany => panic!("too many invitations"),
    }
}

fn pending(db: &Database) -> Vec<i64> {
    db.pending_invitations(NOW)
        .unwrap()
        .into_iter()
        .map(|invitation| invitation.id)
        .collect()
}

fn invitation_rows(db: &Database, action: &str) -> Vec<(Option<String>, String)> {
    db.audit_log()
        .unwrap()
        .into_iter()
        .filter(|entry| entry.kind == "invitation" && entry.action == action)
        .map(|entry| (entry.actor, entry.key))
        .collect()
}

/// #399: the look for the creators runs once for each token that ends, so it must not read the audit
/// log, only the row of each invitation.
#[test]
fn the_creators_of_invitations_are_found_without_reading_the_log() {
    let (_dir, db) = db();
    let conn = db.lock().unwrap();
    let mut explain = conn
        .prepare(&format!("EXPLAIN QUERY PLAN {INVITATION_CREATORS}"))
        .unwrap();
    let plan: Vec<String> = explain
        .query_map([INVITATION_KIND], |row| row.get(3))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(
        plan,
        [
            "SCAN i",
            "SEARCH a USING INDEX audit_log_invitation_creators (key=?)"
        ]
    );
}

/// #320: revoking a token (with what it made), rotating it, revoking every token of an account,
/// and a lower role that revokes a child each revoke the invitations the gone tokens created
/// and nobody redeemed; invitations of a session and of other tokens stay. A dry run keeps
/// them.
#[test]
fn a_revoked_or_rotated_token_takes_its_invitations_along() {
    let (_dir, db) = db();
    let alice = person(&db, "alice", Role::Admin);
    let wide = fields(&["admin:users:write", "tokens:write"], None);
    let (_, _, a) = put(&db, &alice, "a", &wide, 1, NOW);
    let (_, _, b) = put(&db, &alice, "b", &wide, 2, NOW);
    let (_, _, child) = put(
        &db,
        &alice,
        "child",
        &fields_by(&db, &["admin:users:write"], None, a.id),
        3,
        NOW,
    );
    let (_, _, d) = put(&db, &alice, "d", &wide, 4, NOW);
    let by_a = invite(&db, alice.id, &token_actor(alice.id, a.id), 1);
    let by_child = invite(&db, alice.id, &token_actor(alice.id, child.id), 2);
    let by_b = invite(&db, alice.id, &token_actor(alice.id, b.id), 3);
    let by_session = invite(&db, alice.id, &crate::auth::session_actor(alice.id), 4);
    let by_d = invite(&db, alice.id, &token_actor(alice.id, d.id), 5);
    // #323: actors are compared as a whole. The ids of `a` and `b` are the beginning of these.
    let longer = [a.id, b.id].map(|id| {
        let n = u8::try_from(id).unwrap() + 10;
        let actor = format!("{}0", token_actor(alice.id, id));
        assert_eq!(actor, token_actor(alice.id, id * 10));
        invite(&db, alice.id, &actor, n)
    });
    // An actor that names the same token id with another owner is not the token.
    let by_stranger = invite(
        &db,
        alice.id,
        &token_actor(alice.id.saturating_add(50), a.id),
        6,
    );
    let all = [
        by_a,
        by_child,
        by_b,
        by_session,
        by_d,
        longer[0],
        longer[1],
        by_stranger,
    ];
    assert_eq!(pending(&db), all);
    // A dry run of the revocation keeps everything.
    assert!(matches!(
        revoke(&db, &alice, "a", NOW + 1, true),
        TokenRevoke::Revoked { .. }
    ));
    assert_eq!(pending(&db), all);
    // Revoking `a` takes its invitation and its child's.
    assert!(matches!(
        revoke(&db, &alice, "a", NOW + 1, false),
        TokenRevoke::Revoked { .. }
    ));
    assert_eq!(
        pending(&db),
        [by_b, by_session, by_d, longer[0], longer[1], by_stranger]
    );
    assert_eq!(
        invitation_rows(&db, "invitation.revoked"),
        [
            (Some("user:1/token:99".to_owned()), by_a.to_string()),
            (Some("user:1/token:99".to_owned()), by_child.to_string()),
        ]
    );
    // Rotating `b` takes its invitation.
    assert!(matches!(
        rotate_by(&db, &alice, "b", None, 12, NOW + 2),
        TokenRotate::Rotated { .. }
    ));
    assert_eq!(
        pending(&db),
        [by_session, by_d, longer[0], longer[1], by_stranger]
    );
    // Revoking every token of the account takes `d`'s; the session's and the look-alike stay.
    let _ = db
        .revoke_all_tokens(alice.id, &ctx(NOW + 3, false))
        .unwrap();
    assert_eq!(
        pending(&db),
        [by_session, longer[0], longer[1], by_stranger]
    );
    assert_eq!(invitation_rows(&db, "invitation.revoked").len(), 4);
}

/// #320: a token revoked by the cascade of a lower role takes its invitations too, and those of the
/// account itself go, whose tokens may not invite any more (#388); others stay.
#[test]
fn a_lower_role_takes_the_invitations_of_what_it_revokes() {
    let (_dir, db) = db();
    let tree = robot_tree(&db);
    let by_foreign = invite(
        &db,
        tree.bob.id,
        &token_actor(tree.bob.id, tree.foreign.id),
        1,
    );
    let by_t = invite(
        &db,
        tree.robot.id,
        &token_actor(tree.robot.id, tree.t.id),
        2,
    );
    let by_bob = invite(&db, tree.bob.id, "user:2/session", 3);
    let _ = db
        .put_service_account(
            &login("robot"),
            Role::User,
            &Preconditions::default(),
            &ctx(NOW + 1, false),
        )
        .unwrap();
    assert_eq!(pending(&db), [by_bob]);
    assert!(by_t != by_bob && by_foreign != by_bob);
}

/// The kinds an account was told of, newest first.
fn told(db: &Database, user_id: i64) -> Vec<SignInChange> {
    let changes = db.sign_in_changes(user_id).unwrap();
    changes.into_iter().map(|one| one.kind).collect()
}

fn session_of(db: &Database, user: &User) -> crate::Credential {
    let token_hash = token_hash(&Token::from_bytes([77; 32]));
    let session = db
        .create_session(
            &crate::NewSession {
                user_id: user.id,
                token_hash,
                csrf_hash: token_hash,
                replaces: None,
                max_per_user: None,
            },
            &stuffcloud_core::session::Timeouts {
                idle_ms: 1_000,
                absolute_ms: 10_000,
            },
            NOW,
        )
        .unwrap();
    crate::Credential::Session(crate::ActingSession {
        id: session.id,
        token_hash,
        expires_at: NOW + 10_000,
        held: stuffcloud_core::policy::Hold::None,
    })
}

#[test]
fn a_new_token_a_new_secret_and_a_wider_token_are_told() {
    use SignInChange::{ApiTokenChanged as Changed, ApiTokenCreated as Created};
    let (_dir, db) = db();
    let alice = person(&db, "alice", Role::User);
    let acting = db.acting_as(session_of(&db, &alice), NOW);
    let write = |scopes: &[&str], expires_at| {
        let _ = put(&acting, &alice, "ci", &fields(scopes, expires_at), 1, NOW);
        told(&db, alice.id).len()
    };
    let (one, two) = (&["sites:read"][..], &["sites:read", "sites:write"][..]);
    assert_eq!(write(one, Some(NOW + 50)), 1);
    assert_eq!(told(&db, alice.id), [Created]);
    // The same again, and less, says nothing.
    assert_eq!(write(one, Some(NOW + 50)), 1);
    assert_eq!(write(one, Some(NOW + 40)), 1);
    assert_eq!(write(&[], Some(NOW + 40)), 1);
    // More rights, a later end, no end.
    assert_eq!(write(one, Some(NOW + 40)), 2);
    assert_eq!(told(&db, alice.id), [Changed, Created]);
    assert_eq!(write(two, Some(NOW + 30)), 3);
    assert_eq!(write(two, Some(NOW + 31)), 4);
    assert_eq!(write(two, None), 5);
    assert_eq!(write(one, None), 5);
    let rotate = |dry_run| {
        let outcome = acting
            .rotate_token(
                alice.id,
                "ci",
                &secret(2),
                None,
                &Preconditions::default(),
                &ctx(NOW, dry_run),
            )
            .unwrap();
        assert!(matches!(outcome, TokenRotate::Rotated { .. }));
        told(&db, alice.id).len()
    };
    assert_eq!(rotate(true), 5);
    assert_eq!(rotate(false), 6);
    assert_eq!(told(&db, alice.id)[0], Changed);
}

#[test]
fn whose_session_made_the_token_is_told_and_a_token_tells_nobody() {
    let (_dir, db) = db();
    let alice = person(&db, "alice", Role::Admin);
    let robot = db
        .create_user("robot", UserKind::Service, Role::User, None, 1)
        .unwrap();
    // An admin makes one for a service account: it is their session that may be a copied one.
    let acting = db.acting_as(session_of(&db, &alice), NOW);
    let read = fields(&["tokens:write"], None);
    let _ = put(&acting, &robot, "ci", &read, 1, NOW);
    let service = [
        SignInChange::ServiceTokenChanged,
        SignInChange::ServiceTokenCreated,
    ];
    assert_eq!(told(&db, alice.id), service[1..]);
    // More rights: it is still none of hers.
    let wider = fields(&["tokens:write", "sites:write"], None);
    let _ = put(&acting, &robot, "ci", &wider, 1, NOW);
    assert_eq!(told(&db, alice.id), service);
    assert_eq!(told(&db, robot.id), []);
    // The operator makes one: the person is told, a service account has nobody.
    let _ = put(&db, &robot, "host", &read, 2, NOW);
    assert_eq!(told(&db, robot.id), []);
    let bob = person(&db, "bob", Role::User);
    let (_, _, token) = put(&db, &bob, "host", &read, 3, NOW);
    assert_eq!(told(&db, bob.id), [SignInChange::ApiTokenCreated]);
    // What a token makes or rotates lies within it.
    let itself = ActingToken {
        id: token.id,
        hash: secret(3).hash,
    };
    let by_token = db.acting_as(
        crate::Credential::Token {
            token: itself,
            permissions: read.scopes.clone(),
            lacked_factor: false,
        },
        NOW,
    );
    let child = TokenFields {
        issued_by: Some(itself),
        ..read
    };
    let _ = put(&by_token, &bob, "child", &child, 4, NOW);
    let rotated = by_token
        .rotate_token(
            bob.id,
            "child",
            &secret(5),
            Some(&itself),
            &Preconditions::default(),
            &ctx(NOW, false),
        )
        .unwrap();
    assert!(matches!(rotated, TokenRotate::Rotated { .. }));
    assert_eq!(told(&db, bob.id), [SignInChange::ApiTokenCreated]);
}

/// #430: a higher role wakes the tokens that slept, and the person behind it is told, also when a token of
/// theirs gave the role: what wakes up may do more than that token and outlives it.
#[test]
fn who_wakes_the_tokens_of_a_service_account_is_told() {
    let (_dir, db) = db();
    let alice = person(&db, "alice", Role::Admin);
    let robot = db
        .create_user("robot", UserKind::Service, Role::User, None, 1)
        .unwrap();
    // Says nothing of the answer when it fails: it holds the tokens.
    let raise = |by: &Database, role, dry_run, wakes: usize| {
        let login = Login::parse("robot").unwrap();
        let written = by
            .put_service_account(&login, role, &Preconditions::default(), &ctx(NOW, dry_run))
            .unwrap();
        let ServiceWrite::Written { woken, .. } = written else {
            panic!("the role was not written");
        };
        assert!(woken.len() == wakes, "another number of tokens woke up");
    };
    let by_session = db.acting_as(session_of(&db, &alice), NOW);
    // Nothing sleeps: a role alone is no news.
    raise(&by_session, Role::Admin, false, 0);
    raise(&by_session, Role::User, false, 0);
    assert_eq!(told(&db, alice.id), []);
    let asleep = fields(&["admin:audit:read"], None);
    let _ = put(&db, &robot, "asleep", &asleep, 1, NOW);
    raise(&by_session, Role::Admin, true, 1);
    assert_eq!(told(&db, alice.id), []);
    raise(&by_session, Role::Admin, false, 1);
    assert_eq!(told(&db, alice.id), [SignInChange::ServiceTokenChanged]);
    // Going down again tells nobody, and neither does the operator.
    raise(&by_session, Role::User, false, 0);
    raise(&db, Role::Admin, false, 1);
    raise(&db, Role::User, false, 0);
    assert_eq!(told(&db, alice.id).len(), 1);

    let by_token_of = |owner: &User, byte: u8| {
        let users = fields(&["admin:users:write"], None);
        let (_, _, token) = put(&db, owner, "gitops", &users, byte, NOW);
        db.acting_as(
            crate::Credential::Token {
                token: ActingToken {
                    id: token.id,
                    hash: secret(byte).hash,
                },
                permissions: users.scopes,
                lacked_factor: false,
            },
            NOW,
        )
    };
    let before = told(&db, alice.id).len() + 1;
    let by_token = by_token_of(&alice, 2);
    assert_eq!(told(&db, alice.id).len(), before, "her own new token");
    raise(&by_token, Role::Admin, false, 1);
    assert_eq!(told(&db, alice.id).len(), before + 1);
    assert_eq!(told(&db, alice.id)[0], SignInChange::ServiceTokenChanged);
    raise(&by_token, Role::User, false, 0);
    // A token of a service account has nobody behind it who could be told.
    let deployer = db
        .create_user("deployer", UserKind::Service, Role::Admin, None, 1)
        .unwrap();
    raise(&by_token_of(&deployer, 3), Role::Admin, false, 1);
    assert_eq!(told(&db, alice.id).len(), before + 1);
    assert_eq!(told(&db, deployer.id), []);
    assert_eq!(told(&db, robot.id), []);
}

/// #445: the audit row of a new role did not say that tokens work again because of it.
#[test]
fn the_audit_log_names_the_tokens_a_role_wakes() {
    let (_dir, db) = db();
    let robot = db
        .create_user("robot", UserKind::Service, Role::User, None, 1)
        .unwrap();
    let (audit, all) = (
        fields(&["admin:audit:read"], None),
        fields(&["tokens:write"], None),
    );
    let ids = [("one", &audit, 1), ("awake", &all, 2), ("two", &audit, 3)]
        .map(|(name, scopes, byte)| put(&db, &robot, name, scopes, byte, NOW).2.id.to_string());
    let skip = db.audit_log().unwrap().len();
    let set = |role, dry_run| {
        let written = db.put_service_account(
            &Login::parse("robot").unwrap(),
            role,
            &Preconditions::default(),
            &ctx(NOW, dry_run),
        );
        assert!(matches!(written, Ok(ServiceWrite::Written { .. })));
        let rows = db.audit_log().unwrap().into_iter().skip(skip);
        rows.map(|row| (row.action, row.kind, row.key))
            .collect::<Vec<_>>()
    };
    let row =
        |action: &str, kind: &str, key: &str| (action.to_owned(), kind.to_owned(), key.to_owned());
    assert_eq!(set(Role::Admin, true), []);
    let role = row("user.role_changed", "user", &robot.id.to_string());
    let expected = [
        role.clone(),
        row("token.woken", "token", &ids[0]),
        row("token.woken", "token", &ids[2]),
    ];
    assert_eq!(set(Role::Admin, false), expected);
    // Falling asleep again is what the lower role says.
    assert_eq!(set(Role::User, false), [&expected[..], &[role]].concat());
}
