//! Tests of [`crate::tokens`].

#![expect(
    clippy::arithmetic_side_effects,
    reason = "test code: the numbers are small test values and times, and an overflow would be a failed test"
)]

use serde_json::json;
use stuffcloud_core::api_token::{DAY_MS, secret_from};
use stuffcloud_core::policy::{Hold, role_permissions};
use stuffcloud_core::scope::Scopes;
use stuffcloud_core::session::Role;
use stuffcloud_db::{Session, TokenLookup};

use super::*;
use crate::auth::ApiCaller;

const NOW: i64 = 1_800_000_000_000;

fn database() -> (tempfile::TempDir, Database) {
    let dir = tempfile::tempdir().unwrap();
    let db = Database::open(&dir.path().join("t.sqlite3")).unwrap();
    let _ = db.migrate().unwrap();
    (dir, db)
}

fn spec(scopes: &[&str], expires_at: Option<&str>) -> TokenSpec {
    TokenSpec {
        scopes: scopes.iter().map(|scope| (*scope).to_owned()).collect(),
        expires_at: expires_at.map(str::to_owned),
    }
}

fn ctx(dry_run: bool) -> WriteContext {
    WriteContext {
        now: NOW,
        actor: Some("user:1".to_owned()),
        dry_run,
    }
}

fn request(owner: Owner, name: &str, grantor: Grantor) -> TokenRequest {
    TokenRequest {
        owner,
        name: name.to_owned(),
        grantor,
        preconditions: Preconditions::default(),
        ctx: ctx(false),
    }
}

fn session_of(role: Role) -> Grantor {
    Grantor::Session(role_permissions(role))
}

fn person(db: &Database, login: &str, role: Role) -> User {
    db.create_user(login, UserKind::Person, role, None, 1)
        .unwrap()
}

fn service(db: &Database, login: &str, role: Role) -> User {
    db.create_user(login, UserKind::Service, role, None, 1)
        .unwrap()
}

/// The hash of the test secret of 32 bytes `byte`: what a request with it carries.
fn hash_of(byte: u8) -> TokenHash {
    token_hash(secret_from([byte; 32]).token())
}

/// A token grantor with `scopes`, no expiry, the id `token_id` and the secret of byte `byte`.
fn token_grantor(scopes: &[&str], token_id: i64, byte: u8) -> Grantor {
    Grantor::Token {
        has: Scopes::parse(scopes.iter().copied())
            .unwrap()
            .iter()
            .collect(),
        expires_at: None,
        token_id,
        token_hash: hash_of(byte),
    }
}

fn problem_of<T: fmt::Debug>(result: Result<T, Problem>) -> (ProblemKind, String) {
    let problem = result.unwrap_err();
    (problem.kind(), problem.body().detail.unwrap_or_default())
}

#[test]
fn a_pace_admits_a_burst_then_the_sustained_rate() {
    let pace = Pace {
        interval_ms: 100,
        burst: 3,
        overdraft: 0,
    };
    let paces = TokenPaces::new(pace);
    assert!(paces.is_empty());
    for _ in 0..3 {
        assert_eq!(paces.admit(1, 1000), Ok(()));
    }
    assert_eq!(paces.admit(1, 1000), Err(100));
    assert_eq!(paces.len(), 1);
    // Another token has its own pace.
    assert_eq!(paces.admit(2, 1000), Ok(()));
    assert_eq!(paces.len(), 2);
    assert!(!paces.is_empty());
    assert_eq!(paces.admit(1, 1100), Ok(()));
    assert_eq!(paces.admit(1, 1100), Err(100));
    // Idle tokens are swept.
    assert_eq!(paces.sweep(1100), 1, "token 2 is idle");
    assert_eq!(paces.sweep(1100), 0);
    assert_eq!(paces.sweep(1400), 1);
    assert!(paces.is_empty());
}

/// #544: a question counts nothing, and what is counted without a question makes the next one wait. With and without a place in the table.
#[test]
fn what_is_counted_at_once_makes_the_next_one_wait() {
    let pace = Pace {
        interval_ms: 100,
        burst: 3,
        overdraft: 10,
    };
    for capacity in [1, 0] {
        let paces = TokenPaces::with_capacity(pace, capacity);
        for _ in 0..5 {
            assert_eq!(paces.check(1, 1000), Ok(()), "{capacity}");
        }
        assert!(paces.is_empty(), "nothing was counted: {capacity}");
        paces.charge(1, 1000, 2);
        assert_eq!(paces.len(), capacity);
        assert_eq!(paces.check(1, 1000), Ok(()), "{capacity}");
        paces.charge(1, 1000, 4);
        assert_eq!(paces.check(1, 1000), Err(400), "{capacity}");
        assert_eq!(paces.admit(1, 1000), Err(400), "{capacity}");
        assert_eq!(paces.check(1, 1399), Err(1), "{capacity}");
        assert_eq!(paces.check(1, 1400), Ok(()), "{capacity}");
        assert_eq!(paces.admit(1, 1400), Ok(()), "{capacity}");
        assert_eq!(paces.check(1, 1400), Err(100), "{capacity}");
        // The clock is set back: the question alone brings the state down, so the wait runs out.
        paces.charge(1, 1_000_000, 1);
        assert_eq!(paces.check(1, 1000), Err(1100), "{capacity}");
        assert_eq!(paces.check(1, 2099), Err(1), "{capacity}");
        assert_eq!(paces.check(1, 2100), Ok(()), "{capacity}");
    }
}

/// #337: a token that was busy when the clock was set back waited until the clock had caught up.
#[test]
fn a_clock_that_is_set_back_costs_one_interval() {
    let pace = Pace {
        interval_ms: 100,
        burst: 3,
        overdraft: 0,
    };
    for capacity in [1, 0] {
        // Without a place in the table the shared pace follows the same rule.
        let paces = TokenPaces::with_capacity(pace, capacity);
        for _ in 0..3 {
            assert_eq!(paces.admit(1, 1_000_000), Ok(()), "{capacity}");
        }
        assert_eq!(paces.admit(1, 1000), Err(100), "{capacity}");
        // The refusal was kept, so the wait runs down.
        assert_eq!(paces.admit(1, 1099), Err(1), "{capacity}");
        assert_eq!(paces.admit(1, 1100), Ok(()), "{capacity}");
    }
}

/// A clock that moves by `step` on every read.
#[derive(Debug)]
struct Stepping {
    next: std::sync::atomic::AtomicI64,
    step: i64,
}

impl crate::state::Clock for Stepping {
    fn steady_millis(&self) -> i64 {
        self.now_millis()
    }

    fn now_millis(&self) -> i64 {
        self.next
            .fetch_add(self.step, std::sync::atomic::Ordering::SeqCst)
    }
}

/// #337: the age of the hashes counts from the end of the read, so a slow read (600 ms here) does
/// not make the next question read again; and a new secret of this process does.
#[tokio::test]
async fn the_live_hashes_age_from_the_end_of_the_read_and_are_discarded() {
    let state = crate::state::tests::state_with_clock(Arc::new(Stepping {
        next: NOW.into(),
        step: 600,
    }));
    let owner = state
        .database()
        .create_user("robot", UserKind::Service, Role::User, None, NOW)
        .unwrap();
    let live = LiveTokens::default();
    let secret = issued(&secret_from([7; 32]));
    assert!(!live.contain(&state, &secret.hash).await.unwrap());
    let fields = TokenFields {
        scopes: Scopes::none(),
        expires_at: None,
        issued_by: None,
    };
    let _ = state
        .database()
        .put_token(
            owner.id,
            "ci",
            &fields,
            &secret,
            &Preconditions::default(),
            &ctx(false),
        )
        .unwrap();
    // 600 ms after the end of the read, 1200 ms after its start.
    assert!(!live.contain(&state, &secret.hash).await.unwrap());
    live.discard().await;
    assert!(live.contain(&state, &secret.hash).await.unwrap());
    // Debug output tells how many there are and no hash.
    let shown = format!("{live:?}");
    assert!(shown.contains("hashes: 1"), "{shown}");
    assert!(!shown.contains(&format!("{:?}", secret.hash)), "{shown}");
}

/// A discard waits for a read in progress, which may have missed the new secret; otherwise the
/// result of that read would stand.
#[tokio::test]
async fn a_discard_waits_for_the_read_in_progress() {
    let live = Arc::new(LiveTokens::default());
    let mut reading = Arc::clone(&live.snapshot).lock_owned().await;
    let discarding = Arc::clone(&live);
    let mut discard = Box::pin(async move { discarding.discard().await });
    let polled = std::future::poll_fn(|cx| std::task::Poll::Ready(discard.as_mut().poll(cx))).await;
    assert!(polled.is_pending());
    reading.read_at = Some(NOW);
    drop(reading);
    discard.await;
    assert_eq!(live.snapshot.lock().await.read_at, None);
}

#[test]
fn a_full_pace_table_forgets_idle_tokens_and_never_grows() {
    let pace = Pace {
        interval_ms: 100,
        burst: 2,
        overdraft: 0,
    };
    let paces = TokenPaces::with_capacity(pace, 2);
    assert_eq!(paces.admit(1, 0), Ok(()));
    assert_eq!(paces.admit(2, 1000), Ok(()));
    // Token 1 is idle at 1000: it makes room, and token 3 is counted from then on.
    assert_eq!(paces.admit(3, 1000), Ok(()));
    assert_eq!(paces.len(), 2);
    assert_eq!(paces.admit(3, 1000), Ok(()));
    assert_eq!(paces.admit(3, 1000), Err(100));
    // Both are busy now: a new token finds no place, and is counted all the same.
    assert_eq!(paces.admit(4, 1000), Ok(()));
    assert_eq!(paces.admit(4, 1000), Ok(()));
    assert_eq!(paces.admit(4, 1000), Err(100));
    assert_eq!(paces.len(), 2);
    // A remembered token is still counted in a full table.
    assert_eq!(paces.admit(2, 1000), Ok(()));
    assert_eq!(paces.admit(2, 1000), Err(100));
    assert_eq!(TokenPaces::new(TOKEN_PACE).capacity, PACE_CAPACITY);
}

/// #300: a full table admitted the tokens without a place uncounted, so whoever filled it had
/// no pace. They share one now.
#[test]
fn the_tokens_without_a_place_share_one_pace() {
    let pace = Pace {
        interval_ms: 100,
        burst: 2,
        overdraft: 0,
    };
    let paces = TokenPaces::with_capacity(pace, 1);
    // One token whose reserve is spent until 100 000, and so never idle here.
    assert_eq!(paces.admit(1, 1000), Ok(()));
    let _tat = paces.table().tokens.insert(1, 100_000);
    assert_eq!(paces.admit(2, 1000), Ok(()));
    assert_eq!(paces.admit(3, 1000), Ok(()));
    for token in [2, 3, 4] {
        assert_eq!(paces.admit(token, 1000), Err(100), "{token}");
    }
    // After an interval one of them passes, whichever comes first.
    assert_eq!(paces.admit(4, 1100), Ok(()));
    assert_eq!(paces.admit(2, 1100), Err(100));
    assert_eq!(paces.len(), 1);
    // A token that gets a place has its own pace.
    paces.table().tokens.clear();
    assert_eq!(paces.admit(2, 1100), Ok(()));
    assert_eq!(paces.admit(2, 1100), Ok(()));
    assert_eq!(paces.admit(2, 1100), Err(100));
}

/// #306: every request of a token without a place walked through the full table under the lock.
#[test]
fn a_full_table_is_searched_at_most_once_a_second() {
    let pace = Pace {
        interval_ms: 100,
        burst: 2,
        overdraft: 0,
    };
    assert_eq!(PACE_SWEEP_MS, 1000);
    let paces = TokenPaces::with_capacity(pace, 1);
    assert_eq!(paces.admit(1, 5000), Ok(()));
    // The table is full of a busy token: searched, in vain.
    assert_eq!(paces.admit(2, 5000), Ok(()));
    assert_eq!(paces.table().swept_at, Some(5000));
    // Token 1 is idle from 5100 on, but the search is not repeated for 1000 ms.
    assert_eq!(paces.admit(2, 5999), Ok(()));
    assert_eq!(paces.table().swept_at, Some(5000));
    assert!(paces.table().tokens.contains_key(&1));
    assert_eq!(paces.admit(2, 6000), Ok(()));
    assert_eq!(paces.table().swept_at, Some(6000));
    assert!(paces.table().tokens.contains_key(&2));
    assert_eq!(paces.len(), 1);
    // The periodic sweep counts as a search too.
    assert_eq!(paces.sweep(6050), 0);
    assert_eq!(paces.admit(3, 7049), Ok(()));
    assert_eq!(paces.table().swept_at, Some(6050));
    assert_eq!(paces.admit(3, 7050), Ok(()));
    assert_eq!(paces.table().swept_at, Some(7050));
}

#[test]
fn recent_is_within_the_interval_on_both_sides() {
    assert!(!is_recent(None, 0, 1000));
    for (now, recent) in [
        (4000, false),
        (4001, true),
        (5000, true),
        (5999, true),
        (6000, false),
    ] {
        assert_eq!(is_recent(Some(5000), now, 1000), recent, "{now}");
    }
}

#[test]
fn only_a_new_token_in_a_full_table_sweeps_idle_ones() {
    let pace = Pace {
        interval_ms: 100,
        burst: 2,
        overdraft: 0,
    };
    let paces = TokenPaces::with_capacity(pace, 3);
    assert_eq!(paces.admit(1, 0), Ok(()));
    // Token 1 is idle at 1000, but the table has room: a new token sweeps nothing.
    assert_eq!(paces.admit(2, 1000), Ok(()));
    assert_eq!(paces.len(), 2);
    assert_eq!(paces.admit(3, 1000), Ok(()));
    assert_eq!(paces.len(), 3);
    // The table is full, but a remembered token needs no room: still nothing is swept.
    assert_eq!(paces.admit(2, 1000), Ok(()));
    assert_eq!(paces.len(), 3);
    // A new token in the full table sweeps the idle token 1 and takes its place.
    assert_eq!(paces.admit(4, 1000), Ok(()));
    assert_eq!(paces.len(), 3);
    assert_eq!(paces.admit(4, 1000), Ok(()));
    assert_eq!(paces.admit(4, 1000), Err(100));
}

#[test]
fn the_default_pace() {
    assert_eq!(TOKEN_PACE.interval_ms, 100);
    assert_eq!(TOKEN_PACE.burst, 300);
}

#[test]
fn secrets_are_issued_as_hash_and_prefix() {
    let secret = new_secret().unwrap();
    assert_ne!(secret, new_secret().unwrap());
    assert!(secret.looks_random());
    let stored = issued(&secret);
    assert_eq!(stored.hash, token_hash(secret.token()));
    assert_eq!(stored.prefix, secret.visible_prefix());
    assert!(secret.expose().starts_with(&stored.prefix));
}

#[test]
fn answers_with_a_secret_hide_it_from_debug() {
    let secret = secret_from([7; 32]).expose();
    let document = TokenDocument {
        body: spec(&[], None),
        meta: TokenMeta {
            id: 1,
            etag: "\"x\"".to_owned(),
            owner: "alice".to_owned(),
            name: "ci".to_owned(),
            prefix: "sct_07070707".to_owned(),
            created_at: "c".to_owned(),
            updated_at: "u".to_owned(),
            last_used_at: None,
            issued_by: None,
        },
    };
    let written = TokenWritten {
        result: WriteChange::Created,
        dry_run: false,
        diff: Vec::new(),
        resource: Some(document.clone()),
        secret: Some(secret.clone()),
        cascaded: Vec::new(),
    };
    let rotated = TokenRotated {
        dry_run: false,
        secret: Some(secret.clone()),
        resource: document,
        cascaded: Vec::new(),
    };
    for debug in [format!("{written:?}"), format!("{rotated:?}")] {
        assert!(!debug.contains(&secret), "{debug}");
        assert!(debug.contains("<redacted>"), "{debug}");
        assert!(debug.contains("sct_07070707"), "{debug}");
    }
    let without = TokenWritten {
        secret: None,
        ..written.clone()
    };
    assert!(format!("{without:?}").contains("secret: None"));
    // The JSON carries it: that is the one answer that shows it.
    assert_eq!(
        serde_json::to_value(&written).unwrap()["secret"],
        json!(secret)
    );
    assert!(
        serde_json::to_value(&without)
            .unwrap()
            .get("secret")
            .is_none()
    );
    let rotated_value = serde_json::to_value(&rotated).unwrap();
    assert_eq!(rotated_value["secret"], json!(secret));
    let no_secret = TokenRotated {
        secret: None,
        ..rotated
    };
    assert!(format!("{no_secret:?}").contains("secret: None"));
    assert!(
        serde_json::to_value(&no_secret)
            .unwrap()
            .get("secret")
            .is_none()
    );
}

#[test]
fn the_grantor_of_a_request() {
    let user = User {
        id: 3,
        login: "alice".to_owned(),
        kind: UserKind::Person,
        role: Role::User,
        created_at: 0,
    };
    let session = Authentication::Session(Session {
        id: 1,
        user: user.clone(),
        token_hash: [0; 32].into(),
        csrf_hash: [0; 32].into(),
        created_at: NOW,
        last_seen_at: NOW,
        stepped_up_at: None,
        hold: Hold::None,
    });
    assert_eq!(
        Grantor::of(&session, NOW),
        Grantor::Session(role_permissions(Role::User))
    );
    let scopes = Scopes::parse(["sites:write", "admin:users:write"]).unwrap();
    let token = Authentication::Token(ApiCaller {
        owner: user,
        scopes,
        token_id: 9,
        expires_at: Some(NOW + 5),
        token_hash: [7; 32].into(),
        owner_lacks_factor: false,
        awaits_provider: false,
    });
    let grantor = Grantor::of(&token, NOW);
    assert_eq!(
        grantor.acting(),
        Some(ActingToken {
            id: 9,
            hash: [7; 32].into()
        })
    );
    let Grantor::Token {
        has,
        expires_at,
        token_id,
        token_hash,
    } = grantor
    else {
        panic!("not a token")
    };
    assert_eq!(expires_at, Some(NOW + 5));
    assert_eq!(token_id, 9);
    assert_eq!(token_hash, [7; 32].into());
    // Within the owner's role: the admin scope of a user's token grants nothing.
    assert_eq!(
        has,
        Scopes::parse(["sites:write", "sites:read"])
            .unwrap()
            .iter()
            .collect::<BTreeSet<_>>()
    );
    assert_eq!(
        Grantor::of(&Authentication::Anonymous, NOW),
        Grantor::Session(stuffcloud_core::policy::anonymous_permissions())
    );
    assert_eq!(Grantor::Operator.issuer(), Issuer::Operator);
    // Only a token is recorded as the issuer of what it makes.
    assert_eq!(Grantor::Operator.acting(), None);
    assert_eq!(session_of(Role::User).acting(), None);
}

#[test]
fn a_token_is_created_once_with_its_secret() {
    let (_dir, db) = database();
    let alice = person(&db, "alice", Role::User);
    let secret = secret_from([1; 32]);
    let wanted = spec(
        &["tokens:read", "sites:write"],
        Some("2027-02-01T00:00:00Z"),
    );
    let ask = request(Owner::Caller(alice.clone()), "ci", session_of(Role::User));
    let written = put_token(&db, &ask, &wanted, &secret).unwrap();
    assert_eq!(written.result, WriteChange::Created);
    assert!(!written.dry_run);
    assert_eq!(written.secret, Some(secret.expose()));
    let resource = written.resource.unwrap();
    assert_eq!(resource.body.scopes, ["sites:write", "tokens:read"]);
    assert_eq!(
        resource.body.expires_at.as_deref(),
        Some("2027-02-01T00:00:00Z")
    );
    assert_eq!(resource.meta.owner, "alice");
    assert_eq!(resource.meta.name, "ci");
    assert_eq!(resource.meta.prefix, secret.visible_prefix());
    assert_eq!(resource.meta.last_used_at, None);
    assert_eq!(
        written
            .diff
            .iter()
            .map(|change| change.pointer.as_str())
            .collect::<Vec<_>>(),
        ["/scopes", "/expires_at"]
    );
    // The same again: unchanged, no secret, and the new secret is not stored.
    let other = secret_from([2; 32]);
    let again = put_token(&db, &ask, &wanted, &other).unwrap();
    assert_eq!(again.result, WriteChange::Unchanged);
    assert_eq!(again.secret, None);
    assert!(again.diff.is_empty(), "nothing differs");
    assert_eq!(
        db.find_token(&token_hash(other.token()), NOW).unwrap(),
        TokenLookup::Unknown
    );
    // A change: updated, no secret.
    let narrower = spec(&["tokens:read"], Some("2027-02-01T00:00:00Z"));
    let changed = put_token(&db, &ask, &narrower, &other).unwrap();
    assert_eq!(changed.result, WriteChange::Updated);
    assert_eq!(changed.secret, None);
    assert_eq!(changed.diff.len(), 1);
    // A dry run of a create shows no secret and stores nothing.
    let dry = TokenRequest {
        ctx: ctx(true),
        ..request(Owner::Caller(alice.clone()), "dry", session_of(Role::User))
    };
    let would = put_token(&db, &dry, &wanted, &secret_from([3; 32])).unwrap();
    assert_eq!(would.result, WriteChange::Created);
    assert!(would.dry_run);
    assert_eq!(would.secret, None);
    assert_eq!(db.token(alice.id, "dry", NOW).unwrap(), None);
    // Reads.
    let read = read_token(&db, &Owner::Caller(alice.clone()), "ci", NOW).unwrap();
    assert_eq!(read.body, narrower);
    assert_eq!(
        list_tokens(&db, Some(&Owner::Login("alice".to_owned())), NOW)
            .unwrap()
            .tokens,
        std::slice::from_ref(&read)
    );
    assert_eq!(list_tokens(&db, None, NOW).unwrap().tokens, [read]);
}

#[test]
fn names_are_checked() {
    let (_dir, db) = database();
    let alice = person(&db, "alice", Role::User);
    let ask = request(
        Owner::Caller(alice.clone()),
        "Bad Name",
        session_of(Role::User),
    );
    assert_eq!(
        problem_of(put_token(
            &db,
            &ask,
            &spec(&[], None),
            &secret_from([1; 32])
        )),
        (
            ProblemKind::BadRequest,
            format!(
                "\"Bad Name\" is not a token name: {}",
                TokenName::parse("Bad Name").unwrap_err()
            )
        )
    );
    for result in [
        rotate_token(&db, &ask, &secret_from([1; 32])).map(|_rotated| ()),
        revoke_token(&db, &ask).map(|_written| ()),
        read_token(&db, &Owner::Caller(alice), "Bad Name", NOW).map(|_document| ()),
    ] {
        assert_eq!(
            problem_of(result),
            (
                ProblemKind::NotFound,
                "token \"Bad Name\" does not exist".to_owned()
            )
        );
    }
}

/// A real token `issuer` (`tokens:write`, `sites:read`) of `admin`, made by a session: what a
/// token issues records it, and a revoked one issues nothing (`a_revoked_issuer_makes_no_token`).
fn real_issuer(db: &Database, admin: &User) -> i64 {
    let issuer = request(
        Owner::Caller(admin.clone()),
        "issuer",
        session_of(Role::Admin),
    );
    let _ = put_token(
        db,
        &issuer,
        &spec(&["tokens:write", "sites:read"], None),
        &secret_from([9; 32]),
    )
    .unwrap();
    db.token(admin.id, "issuer", NOW).unwrap().unwrap().id
}

/// The token `child` of `admin` records `issuer_id` as its issuer, and `issuer` has none.
fn assert_issued_by(db: &Database, admin: &User, issuer_id: i64) {
    let issued_by = |name: &str| {
        read_token(db, &Owner::Caller(admin.clone()), name, NOW)
            .unwrap()
            .meta
            .issued_by
    };
    assert_eq!(issued_by("child"), Some(issuer_id));
    assert_eq!(issued_by("issuer"), None);
}

#[test]
fn a_token_grants_only_what_it_has() {
    let (_dir, db) = database();
    let admin = person(&db, "root", Role::Admin);
    let has: BTreeSet<Permission> = Scopes::parse(["tokens:write", "sites:read"])
        .unwrap()
        .iter()
        .collect();
    let issuer_id = real_issuer(&db, &admin);
    let grantor = Grantor::Token {
        has,
        expires_at: Some(NOW + DAY_MS),
        token_id: issuer_id,
        token_hash: hash_of(9),
    };
    let ask = request(Owner::Caller(admin.clone()), "child", grantor);
    // Wider: 403, before any field rule.
    assert_eq!(
        problem_of(put_token(
            &db,
            &ask,
            &spec(&["sites:write"], None),
            &secret_from([1; 32])
        )),
        (
            ProblemKind::Forbidden,
            "the issuer does not have sites:write itself; a token can only grant scopes it has"
                .to_owned()
        )
    );
    // Within its scopes but outliving it: 422.
    let problem = put_token(
        &db,
        &ask,
        &spec(&["sites:read"], None),
        &secret_from([1; 32]),
    )
    .unwrap_err();
    assert_eq!(problem.kind(), ProblemKind::ValidationFailed);
    assert_eq!(problem.body().errors.len(), 1);
    // Within both: created.
    let child = spec(&["sites:read"], Some("2027-02-01T00:00:00Z"));
    let at = stuffcloud_core::api_token::parse_timestamp("2027-02-01T00:00:00Z").unwrap();
    let ask = TokenRequest {
        grantor: Grantor::Token {
            has: Scopes::parse(["tokens:write", "sites:read"])
                .unwrap()
                .iter()
                .collect(),
            expires_at: Some(at),
            token_id: issuer_id,
            token_hash: hash_of(9),
        },
        ..ask
    };
    assert_eq!(
        put_token(&db, &ask, &child, &secret_from([1; 32]))
            .unwrap()
            .result,
        WriteChange::Created
    );
    assert_issued_by(&db, &admin, issuer_id);
    // A rotation by a narrower token than the one rotated is refused.
    let wide = request(
        Owner::Caller(admin.clone()),
        "wide",
        session_of(Role::Admin),
    );
    let _ = put_token(
        &db,
        &wide,
        &spec(&["sites:write"], None),
        &secret_from([2; 32]),
    )
    .unwrap();
    let narrow = TokenRequest {
        name: "wide".to_owned(),
        ..ask.clone()
    };
    assert_eq!(
        problem_of(rotate_token(&db, &narrow, &secret_from([3; 32]))).0,
        ProblemKind::Forbidden
    );
    assert!(matches!(
        db.find_token(&token_hash(secret_from([2; 32]).token()), NOW)
            .unwrap(),
        TokenLookup::Active(_)
    ));
    // Revoking it is allowed: that takes nothing.
    assert_eq!(
        revoke_token(&db, &narrow).unwrap().result,
        WriteChange::Deleted
    );
}

/// #367: what is refused because of who asks is marked for the audit log, what is refused for
/// everybody is not. A token may ask for an expiry up to its own.
#[test]
fn a_refusal_because_of_the_issuer_names_its_rule() {
    let (_dir, db) = database();
    let owner = person(&db, "alice", Role::User);
    let token = |expires_at: Option<i64>| Grantor::Token {
        has: Scopes::parse(["sites:read"]).unwrap().iter().collect(),
        expires_at,
        token_id: 1,
        token_hash: hash_of(1),
    };
    let ask = |grantor: &Grantor, scope: &str, expires_at: Option<i64>| {
        let scopes: Vec<Permission> = Scopes::parse([scope]).unwrap().iter().collect();
        let limits = TokenLimits::default();
        check(grantor, &owner, &scopes, expires_at, &limits, NOW)
            .map_err(|problem| (problem.kind(), problem.refusal()))
    };
    let invalid = |rule| Err((ProblemKind::ValidationFailed, rule));
    let beyond = Some("beyond_issuer");
    let until = Some(NOW + 10);
    let expiring = token(until);
    let lasting = token(None);
    let session = session_of(Role::User);
    for grantor in [&expiring, &lasting, &session] {
        assert_eq!(
            ask(grantor, "admin:zones:read", until),
            Err((ProblemKind::Forbidden, beyond)),
            "{grantor:?}"
        );
        // An expiry in the past is nobody's.
        assert_eq!(ask(grantor, "sites:read", Some(NOW)), invalid(None));
        assert_eq!(ask(grantor, "sites:read", until), Ok(()));
    }
    assert_eq!(
        ask(&expiring, "sites:read", Some(NOW + 11)),
        invalid(beyond)
    );
    assert_eq!(ask(&expiring, "sites:read", None), invalid(beyond));
    // As long as the issuer is not longer: this one is refused because the moment is over.
    assert_eq!(
        ask(&token(Some(NOW)), "sites:read", Some(NOW)),
        invalid(None)
    );
    for grantor in [&lasting, &session, &Grantor::Operator] {
        assert_eq!(ask(grantor, "sites:read", None), Ok(()), "{grantor:?}");
        assert_eq!(ask(grantor, "sites:read", Some(NOW + 11)), Ok(()));
    }
    // The operator may, but the role of the owner may not.
    assert_eq!(
        ask(&Grantor::Operator, "admin:zones:read", None),
        invalid(None)
    );
}

#[test]
fn a_revoked_issuer_makes_no_token() {
    let (_dir, db) = database();
    let admin = person(&db, "root", Role::Admin);
    let issuer = request(
        Owner::Caller(admin.clone()),
        "issuer",
        session_of(Role::Admin),
    );
    let _ = put_token(
        &db,
        &issuer,
        &spec(&["tokens:write", "sites:read"], None),
        &secret_from([1; 32]),
    )
    .unwrap();
    let issuer_id = db.token(admin.id, "issuer", NOW).unwrap().unwrap().id;
    let grantor = token_grantor(&["tokens:write", "sites:read"], issuer_id, 1);
    // The issuing token is revoked while its request is still running.
    let _ = revoke_token(&db, &issuer).unwrap();
    let ask = request(Owner::Caller(admin.clone()), "late", grantor);
    assert_eq!(
        problem_of(put_token(
            &db,
            &ask,
            &spec(&["sites:read"], None),
            &secret_from([2; 32])
        )),
        (
            ProblemKind::Unauthenticated,
            "the API token of this request was revoked, rotated or has expired while it ran"
                .to_owned(),
        )
    );
    assert_eq!(db.token(admin.id, "late", NOW).unwrap(), None);
}

/// Whether the test secret of byte `byte` is a live token.
fn alive(db: &Database, byte: u8) -> bool {
    matches!(
        db.find_token(&hash_of(byte), NOW).unwrap(),
        TokenLookup::Active(_)
    )
}

/// Regression of #317: a token rotated (and so got the secret of) or changed tokens it did not
/// make, its own parent among them, through the person routes and the admin routes alike.
#[test]
fn a_token_rotates_and_changes_only_itself_and_what_it_made() {
    let (_dir, db) = database();
    let admin = person(&db, "root", Role::Admin);
    let _robot = service(&db, "robot", Role::User);
    let session = || session_of(Role::Admin);
    let mine = |name: &str, grantor: Grantor| request(Owner::Caller(admin.clone()), name, grantor);
    let robots =
        |name: &str, grantor: Grantor| request(Owner::Login("robot".to_owned()), name, grantor);
    // The parent expires (it has an admin scope); what it makes expires no later.
    let until = Some("2027-02-01T00:00:00Z");
    let read = spec(&["sites:read"], until);
    let _ = put_token(
        &db,
        &mine("parent", session()),
        &spec(&["tokens:write", "sites:read", "admin:tokens:write"], until),
        &secret_from([1; 32]),
    )
    .unwrap();
    let parent = db.token(admin.id, "parent", NOW).unwrap().unwrap();
    let _ = put_token(&db, &mine("peer", session()), &read, &secret_from([2; 32])).unwrap();
    let _ = put_token(
        &db,
        &robots("deploy", session()),
        &read,
        &secret_from([3; 32]),
    )
    .unwrap();
    let token = || {
        token_grantor(
            &["tokens:write", "sites:read", "admin:tokens:write"],
            parent.id,
            1,
        )
    };
    let foreign = (ProblemKind::Forbidden, FOREIGN_TOKEN.to_owned());
    // A token of the same account and a service account's token that it did not make: neither
    // rotated nor changed, even to what they hold already.
    for ask in [mine("peer", token()), robots("deploy", token())] {
        assert_eq!(
            problem_of(rotate_token(&db, &ask, &secret_from([9; 32]))),
            foreign
        );
        assert_eq!(
            problem_of(put_token(&db, &ask, &read, &secret_from([9; 32]))),
            foreign
        );
    }
    assert!(alive(&db, 2) && alive(&db, 3) && !alive(&db, 9));
    // What it made, through either route: created, changed and rotated.
    for (ask, byte) in [(mine("child", token()), 4_u8), (robots("made", token()), 5)] {
        let created = put_token(&db, &ask, &read, &secret_from([byte; 32])).unwrap();
        assert_eq!(created.result, WriteChange::Created);
        assert_eq!(created.resource.unwrap().meta.issued_by, Some(parent.id));
        let changed = put_token(&db, &ask, &spec(&[], until), &secret_from([9; 32])).unwrap();
        assert_eq!(changed.result, WriteChange::Updated);
        let fresh = byte.saturating_add(10);
        let rotated = rotate_token(&db, &ask, &secret_from([fresh; 32])).unwrap();
        assert_eq!(rotated.secret, Some(secret_from([fresh; 32]).expose()));
        assert!(alive(&db, fresh) && !alive(&db, byte));
    }
    // And itself.
    let rotated = rotate_token(&db, &mine("parent", token()), &secret_from([20; 32])).unwrap();
    assert_eq!(
        rotated.cascaded.len(),
        2,
        "what it made goes with the rotation"
    );
}

/// #317: a token that a session rotates while the token's own request runs: the request does
/// nothing (the pattern of `a_revoked_issuer_makes_no_token`).
#[test]
fn a_token_rotated_mid_request_does_nothing() {
    let (_dir, db) = database();
    let admin = person(&db, "root", Role::Admin);
    let mine = |name: &str, grantor: Grantor| request(Owner::Caller(admin.clone()), name, grantor);
    let wide = spec(&["tokens:write", "sites:read"], None);
    let _ = put_token(
        &db,
        &mine("issuer", session_of(Role::Admin)),
        &wide,
        &secret_from([1; 32]),
    )
    .unwrap();
    let issuer_id = db.token(admin.id, "issuer", NOW).unwrap().unwrap().id;
    let _ = put_token(
        &db,
        &mine(
            "child",
            token_grantor(&["tokens:write", "sites:read"], issuer_id, 1),
        ),
        &spec(&["sites:read"], None),
        &secret_from([2; 32]),
    )
    .unwrap();
    // Authenticated with the secret of byte 1; the owner rotates the token meanwhile.
    let stale = || token_grantor(&["tokens:write", "sites:read"], issuer_id, 1);
    let _ = rotate_token(
        &db,
        &mine("issuer", session_of(Role::Admin)),
        &secret_from([3; 32]),
    )
    .unwrap();
    let gone = (
        ProblemKind::Unauthenticated,
        "the API token of this request was revoked, rotated or has expired while it ran".to_owned(),
    );
    assert_eq!(
        problem_of(put_token(
            &db,
            &mine("late", stale()),
            &spec(&["sites:read"], None),
            &secret_from([4; 32])
        )),
        gone
    );
    assert_eq!(
        problem_of(rotate_token(
            &db,
            &mine("issuer", stale()),
            &secret_from([4; 32])
        )),
        gone
    );
    assert_eq!(db.token(admin.id, "late", NOW).unwrap(), None);
    assert!(alive(&db, 3) && !alive(&db, 4));
}

/// #317: the owner narrows a token while a request of it runs that was checked against what it
/// held before: the request grants nothing beyond what it holds now.
#[test]
fn a_token_narrowed_mid_request_grants_nothing_beyond_it() {
    let (_dir, db) = database();
    let admin = person(&db, "root", Role::Admin);
    let mine = |name: &str, grantor: Grantor| request(Owner::Caller(admin.clone()), name, grantor);
    let _ = put_token(
        &db,
        &mine("issuer", session_of(Role::Admin)),
        &spec(&["tokens:write", "sites:read"], None),
        &secret_from([3; 32]),
    )
    .unwrap();
    let issuer_id = db.token(admin.id, "issuer", NOW).unwrap().unwrap().id;
    // What it held when the request was checked (as `effective` spells it: write implies read).
    let current = || token_grantor(&["tokens:write", "tokens:read", "sites:read"], issuer_id, 3);
    let _ = put_token(
        &db,
        &mine("child", current()),
        &spec(&["sites:read"], None),
        &secret_from([5; 32]),
    )
    .unwrap();
    let _ = put_token(
        &db,
        &mine("issuer", session_of(Role::Admin)),
        &spec(&["tokens:write"], None),
        &secret_from([6; 32]),
    )
    .unwrap();
    let beyond = (ProblemKind::Forbidden, BEYOND_ISSUER.to_owned());
    assert_eq!(
        problem_of(put_token(
            &db,
            &mine("late", current()),
            &spec(&["sites:read"], None),
            &secret_from([7; 32])
        )),
        beyond
    );
    assert_eq!(db.token(admin.id, "late", NOW).unwrap(), None);
    // A child that a session widened beyond the token meanwhile: the token, checked against
    // what it held before, may not rotate it.
    let _ = put_token(
        &db,
        &mine("child", current()),
        &spec(&["tokens:read"], None),
        &secret_from([8; 32]),
    )
    .unwrap();
    let _ = put_token(
        &db,
        &mine("child", session_of(Role::Admin)),
        &spec(&["tokens:read", "sites:read"], None),
        &secret_from([9; 32]),
    )
    .unwrap();
    assert_eq!(
        problem_of(rotate_token(
            &db,
            &mine("child", current()),
            &secret_from([10; 32])
        )),
        beyond
    );
    assert!(alive(&db, 8) && !alive(&db, 10));
}

#[test]
fn a_token_that_made_tokens_takes_them_when_revoked_or_rotated() {
    let (_dir, db) = database();
    let admin = person(&db, "root", Role::Admin);
    let robot = service(&db, "robot", Role::User);
    let make = |owner: &User, name: &str, grantor: Grantor, byte: u8| {
        let ask = request(Owner::Caller(owner.clone()), name, grantor);
        let _ = put_token(
            &db,
            &ask,
            &spec(&["sites:read"], None),
            &secret_from([byte; 32]),
        )
        .unwrap();
        db.token(owner.id, name, NOW).unwrap().unwrap().id
    };
    let by = |id: i64, byte: u8| token_grantor(&["tokens:write", "sites:read"], id, byte);
    let session = || session_of(Role::Admin);
    let parent = make(&admin, "parent", session(), 1);
    let child = make(&robot, "child", by(parent, 1), 2);
    let _grandchild = make(&admin, "grandchild", by(child, 2), 3);
    // A dry run lists the family and revokes nothing.
    let dry = TokenRequest {
        ctx: ctx(true),
        ..request(Owner::Caller(admin.clone()), "parent", session())
    };
    let would = revoke_token(&db, &dry).unwrap();
    assert!(would.dry_run);
    let mut names: Vec<&str> = would
        .cascaded
        .iter()
        .map(|document| document.meta.name.as_str())
        .collect();
    names.sort_unstable();
    assert_eq!(names, ["child", "grandchild"]);
    assert_eq!(live_names(&db), ["child", "grandchild", "parent"]);
    // A rotation keeps the token and revokes what it made, and says so.
    let rotated = rotate_token(
        &db,
        &request(Owner::Caller(admin.clone()), "parent", session()),
        &secret_from([4; 32]),
    )
    .unwrap();
    assert_eq!(rotated.cascaded.len(), 2);
    assert_eq!(live_names(&db), ["parent"]);
    let serialized = serde_json::to_value(&rotated).unwrap();
    assert_eq!(serialized["cascaded"].as_array().unwrap().len(), 2);
    // Nothing made: the field is absent, not an empty list.
    let plain = rotate_token(
        &db,
        &request(Owner::Caller(admin.clone()), "parent", session()),
        &secret_from([5; 32]),
    )
    .unwrap();
    assert!(plain.cascaded.is_empty(), "nothing else is revoked");
    assert!(
        serde_json::to_value(&plain)
            .unwrap()
            .get("cascaded")
            .is_none()
    );
    // A revocation names the tokens it took too (the parent's secret is the last rotation's).
    let child = make(&robot, "child", by(parent, 5), 6);
    let _ = make(&admin, "grandchild", by(child, 6), 7);
    let revoked = revoke_token(
        &db,
        &request(Owner::Caller(admin.clone()), "parent", session()),
    )
    .unwrap();
    assert_eq!(revoked.cascaded.len(), 2);
    assert!(live_names(&db).is_empty(), "no token is left");
    let none = TokenWritten {
        cascaded: Vec::new(),
        ..revoked
    };
    assert!(
        serde_json::to_value(&none)
            .unwrap()
            .get("cascaded")
            .is_none()
    );
}

/// The names of the live tokens, sorted.
fn live_names(db: &Database) -> Vec<String> {
    let mut names: Vec<String> = list_tokens(db, None, NOW)
        .unwrap()
        .tokens
        .into_iter()
        .map(|document| document.meta.name)
        .collect();
    names.sort();
    names
}

#[test]
fn every_token_of_an_account_goes_with_what_it_made() {
    let (_dir, db) = database();
    let admin = person(&db, "root", Role::Admin);
    let alice = person(&db, "alice", Role::User);
    let robot = service(&db, "robot", Role::User);
    let make = |owner: &User, name: &str, issued_by: Option<(i64, u8)>, byte: u8| {
        let grantor = issued_by.map_or_else(
            || session_of(Role::Admin),
            |(token_id, by)| token_grantor(&["tokens:write", "sites:read"], token_id, by),
        );
        let ask = request(Owner::Caller(owner.clone()), name, grantor);
        let _ = put_token(
            &db,
            &ask,
            &spec(&["sites:read"], None),
            &secret_from([byte; 32]),
        )
        .unwrap();
        db.token(owner.id, name, NOW).unwrap().unwrap().id
    };
    let mine = make(&alice, "mine", None, 1);
    let _made_for_robot = make(&robot, "made", Some((mine, 1)), 2);
    let _other = make(&admin, "unrelated", None, 3);
    // A dry run reports and keeps.
    let dry = revoke_all_tokens(&db, &Owner::Caller(alice.clone()), &ctx(true)).unwrap();
    assert!(dry.dry_run);
    assert_eq!(dry.revoked, 2);
    assert_eq!(dry.tokens.len(), 2);
    assert_eq!(live_names(&db), ["made", "mine", "unrelated"]);
    // The real one takes the account's tokens and what they made for others, nothing else.
    let done = revoke_all_tokens(&db, &Owner::Caller(alice), &ctx(false)).unwrap();
    assert!(!done.dry_run);
    assert_eq!(done.revoked, 2);
    assert_eq!(live_names(&db), ["unrelated"]);
    // By login, as an admin or the operator does; none left is an empty answer.
    let again = revoke_all_tokens(&db, &Owner::Login("alice".to_owned()), &ctx(false)).unwrap();
    assert_eq!((again.revoked, again.tokens.len()), (0, 0));
    assert_eq!(
        problem_of(revoke_all_tokens(
            &db,
            &Owner::Login("nobody".to_owned()),
            &ctx(false)
        )),
        (
            ProblemKind::NotFound,
            "account \"nobody\" does not exist".to_owned()
        )
    );
    assert_eq!(
        problem_of(revoke_all_tokens(
            &db,
            &Owner::Login("Not A Login".to_owned()),
            &ctx(false)
        ))
        .0,
        ProblemKind::NotFound
    );
    let _ = revoke_all_tokens(&db, &Owner::Login("root".to_owned()), &ctx(false)).unwrap();
    assert!(live_names(&db).is_empty(), "no token is left");
}

#[test]
fn admin_scopes_follow_the_settings_group() {
    let (_dir, db) = database();
    let admin = person(&db, "root", Role::Admin);
    let ask = request(Owner::Caller(admin), "ops", session_of(Role::Admin));
    let in_days =
        |days: i64| format_timestamp(NOW.saturating_add(days.saturating_mul(DAY_MS))).unwrap();
    let wanted = |days: i64| spec(&["admin:zones:write"], Some(&in_days(days)));
    assert_eq!(
        problem_of(put_token(
            &db,
            &ask,
            &spec(&["admin:zones:write"], None),
            &secret_from([1; 32])
        ))
        .0,
        ProblemKind::ValidationFailed
    );
    assert_eq!(
        problem_of(put_token(&db, &ask, &wanted(91), &secret_from([1; 32]))).0,
        ProblemKind::ValidationFailed
    );
    assert_eq!(token_limits(&db).unwrap(), TokenLimits::default());
    let _ = db
        .put(
            SETTINGS_KIND,
            TokenLimits::GROUP,
            "{\"admin_max_days\":120}",
            &Preconditions::default(),
            &ctx(false),
        )
        .unwrap();
    assert_eq!(token_limits(&db).unwrap().admin_max_days, 120);
    assert_eq!(
        put_token(&db, &ask, &wanted(91), &secret_from([1; 32]))
            .unwrap()
            .result,
        WriteChange::Created
    );
    // A lower maximum later: the token keeps working, but a rotation asks to change it first.
    let _ = db
        .put(
            SETTINGS_KIND,
            TokenLimits::GROUP,
            "{\"admin_max_days\":30}",
            &Preconditions::default(),
            &ctx(false),
        )
        .unwrap();
    let ops = TokenRequest {
        name: "ops".to_owned(),
        ..ask
    };
    assert_eq!(
        problem_of(rotate_token(&db, &ops, &secret_from([2; 32]))).0,
        ProblemKind::ValidationFailed
    );
    // A broken stored group is an internal error, not a silent default.
    let _ = db
        .put(
            SETTINGS_KIND,
            TokenLimits::GROUP,
            "{\"admin_max_days\":\"x\"}",
            &Preconditions::default(),
            &ctx(false),
        )
        .unwrap();
    assert_eq!(token_limits(&db).unwrap_err().kind(), ProblemKind::Internal);
}

#[test]
fn a_rotation_gives_a_new_secret_once() {
    let (_dir, db) = database();
    let alice = person(&db, "alice", Role::User);
    let ask = request(Owner::Caller(alice.clone()), "ci", session_of(Role::User));
    let old = secret_from([1; 32]);
    let created = put_token(&db, &ask, &spec(&["sites:read"], None), &old)
        .unwrap()
        .resource
        .unwrap();
    let new = secret_from([2; 32]);
    let dry = TokenRequest {
        ctx: ctx(true),
        ..ask.clone()
    };
    let would = rotate_token(&db, &dry, &new).unwrap();
    assert!(would.dry_run);
    assert_eq!(would.secret, None);
    assert!(matches!(
        db.find_token(&token_hash(old.token()), NOW).unwrap(),
        TokenLookup::Active(_)
    ));
    let rotated = rotate_token(&db, &ask, &new).unwrap();
    assert!(!rotated.dry_run);
    assert_eq!(rotated.secret, Some(new.expose()));
    assert_eq!(rotated.resource.meta.prefix, new.visible_prefix());
    assert_eq!(rotated.resource.meta.etag, created.meta.etag);
    assert_eq!(
        db.find_token(&token_hash(old.token()), NOW).unwrap(),
        TokenLookup::Unknown
    );
    // If-Match: a stale tag fails, the current one passes.
    let stale = TokenRequest {
        preconditions: Preconditions {
            if_match: Some(Condition::parse("\"0123\"").unwrap()),
            if_none_match: None,
        },
        ..ask.clone()
    };
    assert_eq!(
        problem_of(rotate_token(&db, &stale, &secret_from([3; 32]))).0,
        ProblemKind::PreconditionFailed
    );
    assert_eq!(
        problem_of(revoke_token(&db, &stale)).0,
        ProblemKind::PreconditionFailed
    );
    assert_eq!(
        problem_of(put_token(
            &db,
            &stale,
            &spec(&[], None),
            &secret_from([3; 32])
        ))
        .0,
        ProblemKind::PreconditionFailed
    );
    let current = TokenRequest {
        preconditions: Preconditions {
            if_match: Some(Condition::parse(&created.meta.etag).unwrap()),
            if_none_match: None,
        },
        ..ask.clone()
    };
    assert!(rotate_token(&db, &current, &secret_from([4; 32])).is_ok());
    let missing = TokenRequest {
        name: "nope".to_owned(),
        ..ask
    };
    assert_eq!(
        problem_of(rotate_token(&db, &missing, &secret_from([5; 32]))),
        (
            ProblemKind::NotFound,
            "token \"nope\" does not exist".to_owned()
        )
    );
    assert_eq!(
        problem_of(revoke_token(&db, &missing)).0,
        ProblemKind::NotFound
    );
}

#[test]
fn admins_issue_tokens_for_service_accounts_only() {
    let (_dir, db) = database();
    let _alice = person(&db, "alice", Role::User);
    let _robot = service(&db, "robot", Role::User);
    let admin = session_of(Role::Admin);
    let for_alice = request(Owner::Login("alice".to_owned()), "ci", admin.clone());
    assert_eq!(
        problem_of(put_token(&db, &for_alice, &spec(&[], None), &secret_from([1; 32]))),
        (
            ProblemKind::Forbidden,
            "an admin issues tokens for service accounts only; a person's tokens are made by the person"
                .to_owned()
        )
    );
    assert_eq!(
        problem_of(rotate_token(&db, &for_alice, &secret_from([1; 32]))).0,
        ProblemKind::Forbidden
    );
    // The operator may.
    let by_operator = TokenRequest {
        grantor: Grantor::Operator,
        ..for_alice.clone()
    };
    assert_eq!(
        put_token(
            &db,
            &by_operator,
            &spec(&["sites:read"], None),
            &secret_from([1; 32])
        )
        .unwrap()
        .result,
        WriteChange::Created
    );
    // An admin reads and revokes a person's token.
    assert!(read_token(&db, &Owner::Login("alice".to_owned()), "ci", NOW).is_ok());
    assert_eq!(
        revoke_token(&db, &for_alice).unwrap().result,
        WriteChange::Deleted
    );
    // A service account's token: the scopes stay within its role.
    let for_robot = request(Owner::Login("robot".to_owned()), "deploy", admin);
    let problem = put_token(
        &db,
        &for_robot,
        &spec(&["admin:zones:read"], Some("2027-02-01T00:00:00Z")),
        &secret_from([2; 32]),
    )
    .unwrap_err();
    assert_eq!(problem.kind(), ProblemKind::ValidationFailed);
    assert_eq!(
        put_token(
            &db,
            &for_robot,
            &spec(&["sites:write"], None),
            &secret_from([2; 32])
        )
        .unwrap()
        .result,
        WriteChange::Created
    );
    assert!(rotate_token(&db, &for_robot, &secret_from([3; 32])).is_ok());
    // Unknown or impossible logins.
    for login in ["nobody", "Not A Login"] {
        let ask = request(Owner::Login(login.to_owned()), "ci", Grantor::Operator);
        assert_eq!(
            problem_of(put_token(
                &db,
                &ask,
                &spec(&[], None),
                &secret_from([4; 32])
            )),
            (
                ProblemKind::NotFound,
                format!("account {login:?} does not exist")
            )
        );
        assert_eq!(
            problem_of(list_tokens(&db, Some(&ask.owner), NOW)).0,
            ProblemKind::NotFound
        );
    }
}

#[test]
fn an_account_holds_a_bounded_number_of_tokens() {
    let (_dir, db) = database();
    let alice = person(&db, "alice", Role::User);
    for index in 0..MAX_TOKENS_PER_ACCOUNT {
        let ask = request(
            Owner::Caller(alice.clone()),
            &format!("t{index}"),
            session_of(Role::User),
        );
        let _ = put_token(&db, &ask, &spec(&[], None), &new_secret().unwrap()).unwrap();
    }
    let ask = request(Owner::Caller(alice), "one-more", session_of(Role::User));
    assert_eq!(
        problem_of(put_token(
            &db,
            &ask,
            &spec(&[], None),
            &new_secret().unwrap()
        )),
        (
            ProblemKind::LimitReached,
            "an account holds at most 100 tokens; revoke one first".to_owned()
        )
    );
}

#[test]
fn an_owner_that_vanished_is_not_found() {
    let (_dir, db) = database();
    let ghost = User {
        id: 999,
        login: "ghost".to_owned(),
        kind: UserKind::Person,
        role: Role::User,
        created_at: 0,
    };
    let ask = request(Owner::Caller(ghost), "ci", session_of(Role::User));
    assert_eq!(
        problem_of(put_token(
            &db,
            &ask,
            &spec(&[], None),
            &secret_from([1; 32])
        )),
        (
            ProblemKind::NotFound,
            "account \"ghost\" does not exist".to_owned()
        )
    );
}

#[test]
fn service_accounts_through_the_shared_operations() {
    let (_dir, db) = database();
    let none = Preconditions::default();
    let written = put_service_account(
        &db,
        "robot",
        ServiceAccountSpec { role: Role::User },
        &none,
        &ctx(false),
    )
    .unwrap();
    assert_eq!(written.result, WriteChange::Created);
    assert_eq!(written.diff.len(), 1);
    let document = written.resource.unwrap();
    assert_eq!(document.body.role, Role::User);
    assert_eq!(document.meta.login, "robot");
    let account = read_service_account(&db, "robot").unwrap();
    assert_eq!(service_document(&account).unwrap(), document);
    assert_eq!(document.meta.etag, service_etag(&account));
    // The tag is the store's tag of the account in quotes, as in the `ETag` header.
    assert_eq!(
        service_etag(&account),
        format!("\"{}\"", service_account_etag(&account))
    );
    assert!(service_etag(&account).len() > 2);
    assert_eq!(
        list_service_accounts(&db).unwrap().service_accounts,
        std::slice::from_ref(&document)
    );
    let same = put_service_account(
        &db,
        "robot",
        ServiceAccountSpec { role: Role::User },
        &none,
        &ctx(false),
    )
    .unwrap();
    assert_eq!(same.result, WriteChange::Unchanged);
    assert!(same.diff.is_empty(), "nothing differs");
    let stale = Preconditions {
        if_match: Some(Condition::parse("\"0123\"").unwrap()),
        if_none_match: None,
    };
    assert_eq!(
        problem_of(put_service_account(
            &db,
            "robot",
            ServiceAccountSpec { role: Role::Admin },
            &stale,
            &ctx(false)
        ))
        .0,
        ProblemKind::PreconditionFailed
    );
    assert_eq!(
        problem_of(delete_service_account(
            &db,
            "robot",
            &stale,
            SiteFiles::Go,
            &ctx(false)
        ))
        .0,
        ProblemKind::PreconditionFailed
    );
}

#[test]
fn service_accounts_refuse_persons_and_unknown_logins() {
    let (_dir, db) = database();
    let none = Preconditions::default();
    let _ = put_service_account(
        &db,
        "robot",
        ServiceAccountSpec { role: Role::User },
        &none,
        &ctx(false),
    )
    .unwrap();
    let _alice = person(&db, "alice", Role::User);
    assert_eq!(
        problem_of(put_service_account(
            &db,
            "alice",
            ServiceAccountSpec { role: Role::User },
            &none,
            &ctx(false)
        )),
        (
            ProblemKind::Conflict,
            "\"alice\" is a person's account; a service account needs a login of its own"
                .to_owned()
        )
    );
    assert_eq!(
        problem_of(put_service_account(
            &db,
            "Not A Login",
            ServiceAccountSpec { role: Role::User },
            &none,
            &ctx(false)
        )),
        (
            ProblemKind::BadRequest,
            format!(
                "\"Not A Login\" is not a login name: {}",
                Login::parse("Not A Login").unwrap_err()
            )
        )
    );
    for login in ["alice", "nobody", "Not A Login"] {
        assert_eq!(
            problem_of(read_service_account(&db, login)),
            (
                ProblemKind::NotFound,
                format!("service account {login:?} does not exist")
            )
        );
        assert_eq!(
            problem_of(delete_service_account(
                &db,
                login,
                &none,
                SiteFiles::Go,
                &ctx(false)
            ))
            .0,
            ProblemKind::NotFound
        );
    }
    let deleted = delete_service_account(&db, "robot", &none, SiteFiles::Go, &ctx(false)).unwrap();
    assert_eq!(deleted.result, WriteChange::Deleted);
    assert_eq!(deleted.resource, None);
    assert_eq!(deleted.diff.len(), 1);
    assert!(
        list_service_accounts(&db)
            .unwrap()
            .service_accounts
            .is_empty(),
        "no service account is left"
    );
}

#[test]
fn expiry_texts() {
    assert_eq!(expiry_text(None), "never");
    assert_eq!(expiry_text(Some(0)), "1970-01-01T00:00:00Z");
    assert_eq!(expiry_text(Some(-1)), "never");
}

#[test]
fn a_token_document_reports_the_last_use() {
    let (_dir, db) = database();
    let alice = person(&db, "alice", Role::User);
    let secret = secret_from([1; 32]);
    let ask = request(Owner::Caller(alice.clone()), "ci", session_of(Role::User));
    let _ = put_token(&db, &ask, &spec(&[], None), &secret).unwrap();
    let _ = db.find_token(&token_hash(secret.token()), NOW).unwrap();
    let read = read_token(&db, &Owner::Caller(alice), "ci", NOW).unwrap();
    assert_eq!(
        read.meta.last_used_at.as_deref(),
        Some(rfc3339(NOW).unwrap().as_str())
    );
}

proptest::proptest! {
    /// The pace table never holds more than its capacity, whatever the requests.
    #[test]
    fn the_pace_table_stays_bounded(
        requests in proptest::collection::vec((0_i64..12, 0_i64..400), 0..200),
        capacity in 1_usize..6,
    ) {
        let paces = TokenPaces::with_capacity(Pace { interval_ms: 100, burst: 3, overdraft: 0 }, capacity);
        let mut now = 0_i64;
        for (token, step) in requests {
            now += step;
            let _ = paces.admit(token, now);
            proptest::prop_assert!(paces.len() <= capacity);
        }
    }

    /// #300: whatever the capacity, no request is admitted without being counted: all tokens
    /// together get at most one burst per place and one for those without a place, at the start
    /// and then what the interval allows. (A place can be taken over by another token at most
    /// when its old one was idle, that is, when its pace had caught up.)
    #[test]
    fn a_full_pace_table_admits_nothing_uncounted(
        requests in proptest::collection::vec(0_i64..1000, 1..400),
        capacity in 1_usize..6,
    ) {
        let pace = Pace { interval_ms: 100, burst: 3, overdraft: 0 };
        let paces = TokenPaces::with_capacity(pace, capacity);
        // All at one instant: nothing is idle, nothing catches up.
        let admitted = requests
            .iter()
            .filter(|token| paces.admit(**token, 1000).is_ok())
            .count();
        proptest::prop_assert!(admitted <= (capacity + 1) * 3);
        proptest::prop_assert!(paces.len() <= capacity);
    }

    /// With room for every token, a token gets at most its burst plus one request per interval
    /// of the time that passed, and a refusal names a positive wait.
    #[test]
    fn a_remembered_token_never_beats_its_pace(
        requests in proptest::collection::vec((0_i64..4, 0_i64..250), 1..300),
    ) {
        let pace = Pace { interval_ms: 100, burst: 3, overdraft: 0 };
        let paces = TokenPaces::with_capacity(pace, 4);
        let mut now = 0_i64;
        let mut admitted = [0_i64; 4];
        for (token, step) in requests {
            now += step;
            match paces.admit(token, now) {
                Ok(()) => admitted[usize::try_from(token).unwrap()] += 1,
                Err(wait) => proptest::prop_assert!(wait > 0 && wait <= pace.interval_ms),
            }
        }
        for count in admitted {
            proptest::prop_assert!(count <= pace.burst + now / pace.interval_ms);
        }
    }
}
