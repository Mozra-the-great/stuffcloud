//! The reminder to somebody whose time to set up a second factor is nearly over (#566, ADR 0080): one for each count. It waits in the
//! database (`factor_times`) as the mail about sites does, and is due as long as the time is not over: a mailer that is set up later
//! still reminds.

use std::sync::Arc;

use stuffcloud_core::mail::FactorMail;
use stuffcloud_db::{FactorReminder, Round};

use super::{
    Delivery, NOTICE_RETRIES_AT_ONCE, NOTICES_AT_ONCE, UNREAD_ADDRESS, attempt, failed, settle,
    to_owner, working_settings,
};
use crate::resource::rfc3339;
use crate::state::AppState;

/// Starts an attempt for each account to which a reminder is due.
pub(super) async fn notify_once(state: &AppState, delivery: &Delivery, round: Round) {
    if working_settings(state).await.is_none() {
        return;
    }
    let limit = match round {
        Round::First => NOTICES_AT_ONCE,
        Round::Again => NOTICE_RETRIES_AT_ONCE,
    };
    let now = state.now_millis();
    // A failure is logged by `db`; the rows are still there the next time.
    let due = state
        .db(move |db| db.due_factor_reminders(round, limit, now))
        .await
        .unwrap_or_default();
    for user_id in due {
        start(state, delivery, user_id, round).await;
    }
}

/// Waits for a place, marks the attempt and starts it. The place comes first, as for the changes (#430).
async fn start(state: &AppState, delivery: &Delivery, user_id: i64, round: Round) {
    let Ok(place) = Arc::clone(delivery.notices.places(round))
        .acquire_owned()
        .await
    else {
        return;
    };
    let now = state.now_millis();
    let Ok(Some(reminder)) = state
        .db(move |db| db.begin_factor_reminder(user_id, now))
        .await
    else {
        return;
    };
    let (state, delivery) = (state.clone(), delivery.clone());
    let _attempt = tokio::spawn(async move {
        tell(&state, &delivery, reminder).await;
        drop(place);
    });
}

/// One attempt.
async fn tell(state: &AppState, delivery: &Delivery, reminder: FactorReminder) {
    // Without settings (they went away just now) nothing is lost: the rows are due again when the time of the attempt is over.
    let Some(smtp) = working_settings(state).await else {
        return;
    };
    let prepared = to_owner(state, &smtp, reminder.user_id, |app, login| {
        let until = rfc3339(reminder.until).ok()?;
        let mail = FactorMail {
            until: &until,
            app,
            login,
        };
        Some(mail.render_bilingual())
    })
    .await;
    let outcome = match prepared {
        Ok(None) => None,
        Ok(Some(prepared)) => Some(attempt(state, delivery, &prepared).await),
        Err(_problem) => Some(failed(true, UNREAD_ADDRESS)),
    };
    let retry_at = outcome.and_then(|outcome| {
        let failures = reminder.failures.saturating_add(1);
        let wait = settle(state, delivery, outcome, failures)?;
        let wait = i64::try_from(wait.as_millis()).unwrap_or(i64::MAX);
        Some(state.now_millis().saturating_add(wait))
    });
    let _written = state
        .db(move |db| db.finish_factor_reminder(&reminder, retry_at))
        .await;
}
