//! `stuffcloud-app sign-in-changes <login>`: the last changes to the ways an account is logged in to,
//! for an operator somebody asks for help (ADR 0040): the document of the API as JSON.

use stuffcloud_core::account::Login;

use crate::cli::{CommandError, Opener, json, problem_text};
use crate::sign_in_changes::document;

/// Runs the command for the account `login`.
pub(crate) fn work(open: &Opener<'_>, login: &str) -> Result<String, CommandError> {
    let login =
        Login::parse(login).map_err(|error| format!("{login:?} is not a login name: {error}"))?;
    let db = (open.read)()?;
    let user = db
        .user_by_login(&login)
        .map_err(|error| error.to_string())?
        .ok_or_else(|| format!("no account is named {:?}", login.as_str()))?;
    let changes = db
        .sign_in_changes(user.id)
        .map_err(|error| error.to_string())?;
    json(&document(changes).map_err(|problem| problem_text(&problem))?)
}

#[cfg(test)]
#[path = "cli_sign_in_changes_tests.rs"]
mod tests;
