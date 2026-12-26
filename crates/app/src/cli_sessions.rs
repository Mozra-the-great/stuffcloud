//! `stuffcloud-app session ...`: the sessions of a person, as the operator with a shell on the host (#512, ADR 0075): the documents of the
//! API as JSON.

use serde::Serialize;
use stuffcloud_core::account::Login;
use stuffcloud_core::query::SessionsQuery;
use stuffcloud_core::session::Timeouts;
use stuffcloud_db::Database;

use crate::cli::{CommandError, Opener, json, operator_context, problem_text};
use crate::session_list;
use crate::state::{Clock, SystemClock};

/// The answer of `session end`, where the API has an empty one.
#[derive(Serialize)]
struct Ended {
    /// How many sessions have ended.
    ended: u64,
}

fn account(db: &Database, login: &str) -> Result<i64, String> {
    let login =
        Login::parse(login).map_err(|error| format!("{login:?} is not a login name: {error}"))?;
    db.user_by_login(&login)
        .map_err(|error| error.to_string())?
        .map(|user| user.id)
        .ok_or_else(|| format!("no account is named {:?}", login.as_str()))
}

/// What goes along with all sessions: each option at most once, and no other.
fn along(options: &[String]) -> Option<SessionsQuery> {
    let mut query = SessionsQuery::default();
    for option in options {
        let flag = match option.as_str() {
            "--revoke-tokens" => &mut query.revoke_tokens,
            "--end-edit-links" => &mut query.end_edit_links,
            _ => return None,
        };
        if std::mem::replace(flag, true) {
            return None;
        }
    }
    Some(query)
}

/// Runs a `session` command. `timeouts` gets those of the deployment: they say which sessions are still valid.
pub(crate) fn work(
    open: &Opener<'_>,
    timeouts: &dyn Fn() -> Result<Timeouts, String>,
    args: &[String],
) -> Result<String, CommandError> {
    let failed = |problem| CommandError::Failed(problem_text(&problem));
    match args {
        [command, login] if command == "list" => {
            let timeouts = timeouts()?;
            let db = (open.read)()?;
            let user_id = account(&db, login)?;
            let now = SystemClock.now_millis();
            json(&session_list::list(&db, user_id, None, &timeouts, now).map_err(failed)?)
        }
        [command, login, id] if command == "end" => {
            let db = (open.write)()?;
            let user_id = account(&db, login)?;
            let now = SystemClock.now_millis();
            let _was_current =
                session_list::end(&db, user_id, id, None, None, now).map_err(failed)?;
            json(&Ended { ended: 1 })
        }
        [command, login, options @ ..] if command == "end-all" => {
            let query = along(options).ok_or(CommandError::Usage)?;
            let db = (open.write)()?;
            let ctx = operator_context(false);
            json(
                &session_list::end_all(&db, login, None, query, &ctx, |_user_id| ())
                    .map_err(failed)?,
            )
        }
        _ => Err(CommandError::Usage),
    }
}

#[cfg(test)]
#[path = "cli_sessions_tests.rs"]
mod tests;
