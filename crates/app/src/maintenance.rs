//! Periodic housekeeping (A-03): expired sessions, invitations, reset tokens, API tokens, holds of site names (ADR 0047) and handled
//! reports (ADR 0082) are deleted
//! every [`PURGE_INTERVAL`], not only when a login or a lookup happens to see them, so the
//! tables do not grow with sessions nobody returns to. The API tokens go in batches with a
//! [`BATCH_PAUSE`] after each, because the whole server shares one connection (#337). The same run sweeps the forgotten keys
//! out of the login throttles ([`crate::throttle::Throttles::sweep`]), so a full throttle table
//! rarely has to make room under its lock, the idle keys out of the per-token rate limits
//! ([`crate::tokens::TokenPaces::sweep`]), and the passkey ceremonies nobody finished
//! ([`crate::ceremonies::Ceremonies::sweep`]) and logins through the provider ([`crate::single_sign_on::Flows::sweep`]). It also says how many audit rows are missing, when that was not
//! said yet (#395).
//!
//! After the deletion of an account the same run takes what is left of it out of the free space of the database
//! file and out of the write-ahead log ([`clean_file`], ADR 0045).
//!
//! Every run also moves the hold of the address of the app on, so it ends 90 days after the app last ran there, and cuts
//! the hold of a former address that a wrong clock made too long
//! ([`stuffcloud_db::app_addresses`]).
//!
//! The rows of the audit log go when they are older than the configured retention
//! (`STUFFCLOUD_AUDIT_RETENTION_DAYS`, 12 months by default, ADR 0035), in batches too.

use std::time::Duration;

use tokio::task::JoinHandle;

use stuffcloud_db::{CASES_KEPT_MS, Traces};

use crate::access::flush_audit_gap;
use crate::state::AppState;

/// How often the purge runs.
pub const PURGE_INTERVAL: Duration = Duration::from_mins(10);

/// How long the purge leaves the database to the others after a batch of API tokens. Releasing the
/// connection alone is not enough: whoever takes it again at once can win against those who wait.
pub const BATCH_PAUSE: Duration = Duration::from_millis(10);

/// Most batches of API tokens, and of audit rows, in one run; what is left waits for the next one.
const MAX_BATCHES: usize = 1000;

/// A purge that removed nothing (the usual one) is not worth a log line.
const fn worth_logging(purged: usize) -> bool {
    purged > 0
}

/// Forgets the logins through the sign-in provider that lie in the future, because the clock ran ahead (ADR 0081): at the start and with each
/// purge. A failure is logged and the next run tries again.
pub async fn forget_future_logins(state: &AppState) {
    let now = state.now_millis();
    let forgotten = state
        .db(move |db| db.forget_future_logins(now))
        .await
        .unwrap_or(0);
    if worth_logging(forgotten) {
        tracing::warn!(
            target: "stuffcloud::maintenance",
            accounts = forgotten,
            "logins through the sign-in provider that lie in the future were forgotten: the clock was wrong; who logs in through the provider only has to do so again"
        );
    }
}

/// One purge: expired sessions (one audit row each), expired tokens, ended holds of names and the reports that were handled half a year ago ([`CASES_KEPT_MS`], ADR 0082), and the throttles'
/// forgotten keys, and logins that lie in the future ([`forget_future_logins`]). Returns how many rows went; a failure is logged and the next run tries
/// again.
pub async fn purge_once(state: &AppState) -> usize {
    purge_with(state, async || tokio::time::sleep(BATCH_PAUSE).await).await
}

/// [`purge_once`] with `between` after each batch of API tokens, while the database is free.
async fn purge_with<F: AsyncFn()>(state: &AppState, between: F) -> usize {
    let timeouts = state.auth().timeouts;
    let now = state.now_millis();
    let _swept = state.accounts().throttles().sweep(now);
    let _idle = state.token_paces().sweep(now);
    let _unfinished = state.passkeys().ceremonies().sweep(now);
    let _unfinished = state.single_sign_on().flows().sweep(now);
    forget_future_logins(state).await;
    let app_host = state.auth().app_origin.host().to_owned();
    let mut purged = state
        .db(move |db| {
            // The running app moves the hold of its own address on (#457).
            db.hold_app_address(&app_host, now)?;
            let sessions = db.purge_expired_sessions(&timeouts, now)?;
            let tokens = db.purge_expired_tokens(now)?;
            let names = db.purge_ended_name_holds(now)?;
            let cases = db.purge_cases(now.saturating_sub(CASES_KEPT_MS))?;
            Ok([sessions, tokens, names, cases]
                .into_iter()
                .fold(0, usize::saturating_add))
        })
        .await
        .unwrap_or(0);
    for _batch in 0..MAX_BATCHES {
        let deleted = state
            .db(move |db| db.purge_expired_api_tokens(now))
            .await
            .unwrap_or(0);
        if deleted == 0 {
            break;
        }
        purged = purged.saturating_add(deleted);
        between().await;
    }
    if worth_logging(purged) {
        tracing::info!(target: "stuffcloud::maintenance", purged, "expired sessions, tokens, name holds and old reports purged");
    }
    purged
}

/// Removes the rows of the audit log that are older than the retention, in batches with a pause after
/// each. Returns how many; a failure is logged and the next run tries again.
pub async fn purge_audit_once(state: &AppState) -> usize {
    purge_audit_with(state, async || tokio::time::sleep(BATCH_PAUSE).await).await
}

/// [`purge_audit_once`] with `between` after each batch, while the database is free.
async fn purge_audit_with<F: AsyncFn()>(state: &AppState, between: F) -> usize {
    let cutoff = state.audit_cutoff(state.now_millis());
    let mut purged: usize = 0;
    for _batch in 0..MAX_BATCHES {
        let removed = state
            .db(move |db| db.purge_audit_log(cutoff))
            .await
            .unwrap_or(0);
        if removed == 0 {
            break;
        }
        purged = purged.saturating_add(removed);
        between().await;
    }
    if worth_logging(purged) {
        tracing::info!(target: "stuffcloud::maintenance", purged, "old rows of the audit log removed");
    }
    purged
}

/// Takes what deleted accounts, and texts that were read once, left in the database file out of it; nothing to do is the usual case. Returns
/// what is still there, `None` when that failed. The next run tries again; what another program holds up
/// is in the log, because only the operator can end that.
pub async fn clean_file(state: &AppState) -> Option<Traces> {
    let now = state.now_millis();
    let left = state.db(move |db| db.remove_traces(now)).await.ok();
    if left == Some(Traces::Held) {
        tracing::warn!(
            target: "stuffcloud::maintenance",
            "deleted accounts, or texts that were read once, have traces in the write-ahead log of the database, because another program reads it; trying again in ten minutes"
        );
    }
    left
}

/// Runs [`purge_once`], [`purge_audit_once`] and [`clean_file`] every `period` (the first run after one period) until the task is
/// aborted or the runtime stops.
#[must_use]
pub fn spawn_purger(state: AppState, period: Duration) -> JoinHandle<()> {
    tokio::spawn(async move {
        let mut ticks = tokio::time::interval(period);
        ticks.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        let _immediate = ticks.tick().await;
        loop {
            let _tick = ticks.tick().await;
            let _purged = purge_once(&state).await;
            let _old = purge_audit_once(&state).await;
            let _left = clean_file(&state).await;
            flush_audit_gap(&state, false);
        }
    })
}

#[cfg(test)]
mod tests {
    use stuffcloud_core::session::{Role, UserKind};
    use stuffcloud_core::token::Token;
    use stuffcloud_db::{NewSession, token_hash};

    use super::*;

    fn expired_session(state: &AppState) -> i64 {
        let db_user = state_db(state)
            .create_user("alice", UserKind::Person, Role::User, None, 0)
            .unwrap();
        let _ = state_db(state)
            .create_session(
                &NewSession {
                    user_id: db_user.id,
                    token_hash: token_hash(&Token::from_bytes([1; 32])),
                    csrf_hash: token_hash(&Token::from_bytes([2; 32])),
                    replaces: None,
                    max_per_user: None,
                },
                &state.auth().timeouts,
                0,
            )
            .unwrap();
        db_user.id
    }

    fn state_db(state: &AppState) -> std::sync::Arc<stuffcloud_db::Database> {
        state.database()
    }

    /// ADR 0045: a deletion leaves work, and the clean-up does it once. Only the operator can end what
    /// another program holds up, so that is a warning (`tests/integration/account_data.rs`).
    #[tokio::test]
    async fn the_file_is_cleaned_after_a_deletion() {
        let state = crate::state::tests::state();
        assert_eq!(clean_file(&state).await, Some(Traces::Gone));
        let user = expired_session(&state);
        let _gone = state_db(&state)
            .delete_own_account(
                user,
                &stuffcloud_db::Preconditions::default(),
                stuffcloud_db::SiteFiles::Go,
                &stuffcloud_db::store::WriteContext {
                    now: 1,
                    actor: None,
                    dry_run: false,
                },
            )
            .unwrap();
        assert_eq!(clean_file(&state).await, Some(Traces::Gone));
    }

    /// The names of deleted sites are free again after 90 days, and the rows go (ADR 0047).
    #[tokio::test]
    async fn a_purge_forgets_ended_holds_of_names() {
        let state = crate::state::tests::state();
        crate::stranded::tests::with_a_site(&state_db(&state));
        let ctx = stuffcloud_db::store::WriteContext {
            now: state.now_millis() - 90 * 24 * 60 * 60 * 1000,
            actor: None,
            dry_run: false,
        };
        crate::stranded::tests::publish(
            &state_db(&state),
            &stuffcloud_core::zone::Domain::parse("example.org").unwrap(),
            &stuffcloud_core::Subdomain::parse("garden").unwrap(),
            1,
        );
        crate::stranded::tests::delete(
            &state_db(&state),
            &stuffcloud_core::zone::Domain::parse("example.org").unwrap(),
            &stuffcloud_core::Subdomain::parse("garden").unwrap(),
            &ctx,
        );
        assert_eq!(purge_once(&state).await, 1);
        assert_eq!(purge_once(&state).await, 0);
    }

    /// The running app moves the hold of its own address on, and only of that one (#457).
    #[tokio::test]
    async fn a_purge_holds_the_address_of_the_app() {
        let state = crate::state::tests::state();
        let db = state_db(&state);
        let now = state.now_millis();
        let host = state.auth().app_origin.host().to_owned();
        assert_eq!(purge_once(&state).await, 0);
        let end = now + 90 * 24 * 60 * 60 * 1000;
        assert_eq!(db.former_app_hosts("", end - 1).unwrap(), [host]);
    }

    #[tokio::test]
    async fn a_purge_deletes_expired_sessions_and_tokens() {
        let state = crate::state::tests::state();
        let user = expired_session(&state);
        let admin = state_db(&state)
            .create_user("admin", UserKind::Person, Role::Admin, None, 0)
            .unwrap();
        let _ = state_db(&state)
            .create_invitation(
                &token_hash(&Token::from_bytes([3; 32])),
                None,
                Some((admin.id, &stuffcloud_db::auth::session_actor(admin.id))),
                1,
                0,
            )
            .unwrap();
        state
            .accounts()
            .throttles()
            .reserve_client(
                stuffcloud_core::client_ip::Bucket::of(std::net::IpAddr::from([192, 0, 2, 1])),
                0,
            )
            .unwrap()
            .failed(0);
        assert_eq!(state.accounts().throttles().sizes()[0], 1);
        // An API token that expired at 1 ms, and its rate-limit key.
        let issued = stuffcloud_db::IssuedSecret {
            hash: token_hash(&Token::from_bytes([4; 32])),
            prefix: "sct_04040404".to_owned(),
        };
        let fields = stuffcloud_db::TokenFields {
            scopes: stuffcloud_core::scope::Scopes::none(),
            expires_at: Some(1),
            issued_by: None,
        };
        let _ = state_db(&state)
            .put_token(
                user,
                "ci",
                &fields,
                &issued,
                &stuffcloud_db::Preconditions::default(),
                &stuffcloud_db::WriteContext {
                    now: 0,
                    actor: None,
                    dry_run: false,
                },
            )
            .unwrap();
        assert!(state.token_paces().admit(9, 0).is_ok());
        assert_eq!(state.token_paces().len(), 1);
        assert_eq!(purge_once(&state).await, 3);
        assert_eq!(state.token_paces().len(), 0);
        assert_eq!(state_db(&state).session_count(user).unwrap(), 0);
        // The failure of 1970 is long forgotten: the sweep took it out.
        assert_eq!(state.accounts().throttles().sizes()[0], 0);
        assert_eq!(purge_once(&state).await, 0);
    }

    /// #395: when no row follows a gap, nothing else says how many are missing.
    #[tokio::test]
    async fn the_purger_says_how_many_audit_rows_are_missing() {
        let state = crate::state::tests::state();
        let log = state.audit_gap_log();
        let earlier = std::time::Instant::now()
            .checked_sub(Duration::from_mins(2))
            .unwrap();
        assert_eq!(log.admit_at(earlier), Some(0));
        assert_eq!(log.admit_at(earlier), None);
        let purger = spawn_purger(state.clone(), Duration::from_millis(1));
        // Every run sweeps the idle paces first: when the second one has, the first one is over.
        for _run in 0..2 {
            assert!(state.token_paces().admit(9, 0).is_ok());
            tokio::time::timeout(Duration::from_secs(30), async {
                while !state.token_paces().is_empty() {
                    tokio::time::sleep(Duration::from_millis(1)).await;
                }
            })
            .await
            .unwrap();
        }
        assert_eq!(log.flush(true), None, "it was said");
        purger.abort();
    }

    /// #337: a purge of many expired tokens held the only connection for its whole length. Others
    /// read and write between the batches.
    #[tokio::test]
    async fn the_database_is_free_between_the_batches_of_a_purge() {
        let state = crate::state::tests::state();
        for account in 0..3_u8 {
            let user = state_db(&state)
                .create_user(
                    &format!("robot{account}"),
                    UserKind::Service,
                    Role::User,
                    None,
                    0,
                )
                .unwrap();
            for index in 0..100_u8 {
                let mut bytes = [account; 32];
                bytes[0] = index;
                let _ = state_db(&state)
                    .put_token(
                        user.id,
                        &format!("t{index}"),
                        &stuffcloud_db::TokenFields {
                            scopes: stuffcloud_core::scope::Scopes::none(),
                            expires_at: Some(1),
                            issued_by: None,
                        },
                        &stuffcloud_db::IssuedSecret {
                            hash: token_hash(&Token::from_bytes(bytes)),
                            prefix: "sct_04040404".to_owned(),
                        },
                        &stuffcloud_db::Preconditions::default(),
                        &stuffcloud_db::WriteContext {
                            now: 0,
                            actor: None,
                            dry_run: false,
                        },
                    )
                    .unwrap();
            }
        }
        let left = std::sync::Mutex::new(Vec::new());
        let purged = purge_with(&state, async || {
            let rows = state
                .db(|db| {
                    // At time 0 every row that is still there is live.
                    let rows = db.live_token_hashes(0)?.len();
                    let _written = db.create_user(
                        &format!("user{rows}"),
                        UserKind::Person,
                        Role::User,
                        None,
                        0,
                    )?;
                    Ok(rows)
                })
                .await
                .unwrap();
            left.lock().unwrap().push(rows);
        })
        .await;
        assert_eq!(purged, 300);
        assert_eq!(left.into_inner().unwrap(), [200, 100, 0]);
    }

    /// Rows go one day and a moment after the retention, in batches; the database is free in between.
    #[tokio::test]
    async fn old_audit_rows_go_in_batches_and_the_others_stay() {
        let now = crate::state::tests::state().now_millis();
        let state = crate::state::tests::state().with_audit_retention(100);
        let day = stuffcloud_core::api_token::DAY_MS;
        let batch = stuffcloud_db::AUDIT_PURGE_BATCH;
        for _row in 0..=batch {
            state_db(&state)
                .record_security_event(None, "x", "y", "old", now - 101 * day)
                .unwrap();
        }
        state_db(&state)
            .record_security_event(None, "x", "y", "young", now - 99 * day)
            .unwrap();
        let pauses = std::sync::atomic::AtomicUsize::new(0);
        let purged = purge_audit_with(&state, async || {
            let _rows = state.db(|db| Ok(db.audit_log()?.len())).await.unwrap();
            let _before = pauses.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        })
        .await;
        assert_eq!(purged, batch + 1);
        assert_eq!(pauses.into_inner(), 2);
        let left: Vec<String> = state_db(&state)
            .audit_log()
            .unwrap()
            .into_iter()
            .map(|entry| entry.key)
            .collect();
        assert_eq!(left, ["young"]);
        assert_eq!(purge_audit_once(&state).await, 0);
    }

    #[test]
    fn the_retention_is_a_year_unless_the_operator_says_otherwise() {
        let state = crate::state::tests::state();
        let day = stuffcloud_core::api_token::DAY_MS;
        assert_eq!(state.audit_cutoff(400 * day), 35 * day);
        assert_eq!(
            state.with_audit_retention(90).audit_cutoff(400 * day),
            310 * day
        );
    }

    #[test]
    fn a_purge_is_logged_only_when_it_removed_something() {
        assert!(!worth_logging(0));
        assert!(worth_logging(1));
        assert!(worth_logging(2));
    }

    #[tokio::test]
    async fn the_purger_runs_periodically() {
        let state = crate::state::tests::state();
        let user = expired_session(&state);
        // Its audit rows are of 1970, so the same task removes them, all but the newest row.
        let task = spawn_purger(state.clone(), Duration::from_millis(20));
        let mut waited = 0;
        while state_db(&state).session_count(user).unwrap() > 0
            || state_db(&state).audit_log().unwrap().len() > 1
        {
            assert!(waited < 500, "the purger did not run");
            tokio::time::sleep(Duration::from_millis(10)).await;
            waited += 1;
        }
        task.abort();
        assert!(task.await.unwrap_err().is_cancelled());
    }
}
