//! Periodic housekeeping (A-03): expired sessions, invitations, reset tokens and API tokens are deleted
//! every [`PURGE_INTERVAL`], not only when a login or a lookup happens to see them, so the
//! tables do not grow with sessions nobody returns to. The same run sweeps the forgotten keys
//! out of the login throttles ([`crate::throttle::Throttles::sweep`]), so a full throttle table
//! rarely has to make room under its lock, and the idle keys out of the per-token rate limits
//! ([`crate::tokens::TokenPaces::sweep`]).

use std::time::Duration;

use tokio::task::JoinHandle;

use crate::state::AppState;

/// How often the purge runs.
pub const PURGE_INTERVAL: Duration = Duration::from_mins(10);

/// A purge that removed nothing (the usual one) is not worth a log line.
const fn worth_logging(purged: usize) -> bool {
    purged > 0
}

/// One purge: expired sessions (one audit row each) and expired tokens, and the throttles'
/// forgotten keys. Returns how many rows went; a failure is logged and the next run tries
/// again.
pub async fn purge_once(state: &AppState) -> usize {
    let timeouts = state.auth().timeouts;
    let now = state.now_millis();
    let _swept = state.accounts().throttles().sweep(now);
    let _idle = state.token_paces().sweep(now);
    let purged = state
        .db(move |db| {
            let sessions = db.purge_expired_sessions(&timeouts, now)?;
            let tokens = db.purge_expired_tokens(now)?;
            let api_tokens = db.purge_expired_api_tokens(now)?;
            Ok(sessions.saturating_add(tokens).saturating_add(api_tokens))
        })
        .await
        .unwrap_or(0);
    if worth_logging(purged) {
        tracing::info!(target: "stuffcloud::maintenance", purged, "expired sessions and tokens purged");
    }
    purged
}

/// Runs [`purge_once`] every `period` (the first run after one period) until the task is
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
                admin.id,
                &stuffcloud_db::auth::session_actor(admin.id),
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
        let task = spawn_purger(state.clone(), Duration::from_millis(20));
        let mut waited = 0;
        while state_db(&state).session_count(user).unwrap() > 0 {
            assert!(waited < 500, "the purger did not run");
            tokio::time::sleep(Duration::from_millis(10)).await;
            waited += 1;
        }
        task.abort();
        assert!(task.await.unwrap_err().is_cancelled());
    }
}
