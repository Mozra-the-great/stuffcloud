//! `stuffcloud-app identity ...`: the accounts of the provider that any account is linked with, as the
//! operator with a shell on the host (A-06, ADR 0043). Linking is not possible here: that takes the
//! browser of the person, who logs in to the provider.

use stuffcloud_core::account::Login;
use stuffcloud_core::csrf::Origin;
use stuffcloud_core::passkey::RelyingParty;
use stuffcloud_db::{Database, User};

use crate::cli::{CommandError, Opener, json, operator_context, problem_text};
use crate::cli_user::arguments;
use crate::identities;
use crate::problem::Problem;

fn failing<T>(result: Result<T, Problem>) -> Result<T, CommandError> {
    result.map_err(|problem| problem_text(&problem).into())
}

fn account(db: &Database, login: &str) -> Result<User, String> {
    let login =
        Login::parse(login).map_err(|error| format!("{login:?} is not a login name: {error}"))?;
    db.user_by_login(&login)
        .map_err(|error| error.to_string())?
        .ok_or_else(|| format!("no account is named {:?}", login.as_str()))
}

/// Whether a passkey is a way in depends on the app address.
fn relying_party(app: &Origin) -> Option<RelyingParty> {
    RelyingParty::of(app).ok()
}

/// Runs an `identity` command; the answer is the document of the API as JSON.
pub(crate) fn work(open: &Opener<'_>, args: &[String]) -> Result<String, CommandError> {
    let args = arguments(args, &[]).ok_or(CommandError::Usage)?;
    match (args.words.as_slice(), args.dry_run) {
        (["list", login], false) => {
            let db = (open.read)()?;
            let user = account(&db, login)?;
            json(&failing(identities::list(&db, &user))?)
        }
        (["unlink", login, id], dry_run) => {
            let party = relying_party(&(open.app)()?);
            let db = (open.write)()?;
            let user = account(&db, login)?;
            json(&failing(identities::unlink(
                &db,
                &user,
                id,
                None,
                &operator_context(dry_run),
                party.as_ref().map(RelyingParty::id),
            ))?)
        }
        _ => Err(CommandError::Usage),
    }
}

#[cfg(test)]
#[path = "cli_identities_tests.rs"]
mod tests;
