//! `stuffcloud-app limits ...`: the limits of one account, as the operator. The same documents, rules and audit rows
//! as the API ([`crate::account_limits`]); the document of `put` comes on stdin. The operator has no entity tags: a
//! `put` replaces whatever is there now.

use std::io::Read;

use stuffcloud_db::Preconditions;

use crate::account_limits;
use crate::cli::{CommandError, Opener, json, operator_context, problem_text};
use crate::cli_settings::document;
use crate::cli_user::arguments;
use crate::problem::Problem;
use crate::resource::parse_document;

/// Runs a `limits` command; the answer is the document of the API as JSON.
pub(crate) fn work(
    open: &Opener<'_>,
    args: &[String],
    input: &mut dyn Read,
) -> Result<String, CommandError> {
    let args = arguments(args, &[]).ok_or(CommandError::Usage)?;
    let failed = |problem: Problem| CommandError::Failed(problem_text(&problem));
    let ctx = operator_context(args.dry_run);
    match (args.words.as_slice(), args.dry_run) {
        (["get", login], false) => {
            json(&account_limits::read(&(open.read)()?, login, ctx.now).map_err(failed)?)
        }
        (["put", login], _) => {
            let limits = parse_document(&document(input)?).map_err(failed)?;
            let none = Preconditions::default();
            json(
                &account_limits::put(&(open.write)()?, login, &limits, &none, &ctx)
                    .map_err(failed)?,
            )
        }
        _ => Err(CommandError::Usage),
    }
}

#[cfg(test)]
#[path = "cli_limits_tests.rs"]
mod tests;
