//! `stuffcloud-app user ...`: the accounts of persons, as the operator (A-09, ADR 0032). The same
//! documents and rules as the API ([`crate::admin_accounts`]), except that the operator has no
//! account and so no own one to protect; the last usable admin stays here too.

use stuffcloud_core::admin_account::{AccountQuery, AccountState, AdminAccountSpec};
use stuffcloud_core::session::Role;
use stuffcloud_db::Preconditions;

use crate::admin_accounts;
use crate::cli::{CommandError, Opener, json, operator_context, problem_text};

/// The arguments of a `user` command.
#[derive(Debug, Default, PartialEq, Eq)]
struct Arguments<'a> {
    words: Vec<&'a str>,
    /// `--search`, `--role`, `--state`, `--limit` and `--after` with their values, each at most
    /// once: the parameters of the list have the same names.
    filters: Vec<(&'a str, &'a str)>,
    dry_run: bool,
}

/// Splits arguments into words and options; `None` for an unknown or repeated option or one without
/// its value.
fn arguments(args: &[String]) -> Option<Arguments<'_>> {
    let mut parsed = Arguments::default();
    let mut rest = args.iter().map(String::as_str);
    while let Some(arg) = rest.next() {
        match arg {
            "--dry-run" => parsed.dry_run = true,
            "--search" | "--role" | "--state" | "--limit" | "--after" => {
                let name = arg.trim_start_matches('-');
                if parsed.filters.iter().any(|(known, _value)| *known == name) {
                    return None;
                }
                parsed.filters.push((name, rest.next()?));
            }
            option if option.starts_with("--") => return None,
            word => parsed.words.push(word),
        }
    }
    Some(parsed)
}

/// Runs a `user` command; the answer is the document of the API as JSON.
pub(crate) fn work(open: &Opener<'_>, args: &[String]) -> Result<String, CommandError> {
    let args = arguments(args).ok_or(CommandError::Usage)?;
    let failed = |problem| CommandError::Failed(problem_text(&problem));
    match (args.words.as_slice(), args.filters.as_slice(), args.dry_run) {
        (["list"], filters, false) => {
            let mut query = AccountQuery::default();
            for (name, value) in filters {
                query
                    .set(name, value)
                    .map_err(|error| CommandError::Failed(error.to_string()))?;
            }
            json(&admin_accounts::list(&(open.read)()?, &query).map_err(failed)?)
        }
        (["get", login], [], false) => {
            json(&admin_accounts::read(&(open.read)()?, login).map_err(failed)?)
        }
        (["put", login, role, state], [], dry_run) => {
            let spec = AdminAccountSpec {
                role: Role::parse(role).map_err(|_unknown| {
                    format!("{role:?} is not a role (user, moderator or admin)")
                })?,
                state: AccountState::parse(state)
                    .map_err(|_unknown| format!("{state:?} is not a state (active or disabled)"))?,
            };
            json(
                &admin_accounts::put(
                    &(open.write)()?,
                    login,
                    spec,
                    None,
                    &Preconditions::default(),
                    &operator_context(dry_run),
                )
                .map_err(failed)?,
            )
        }
        _ => Err(CommandError::Usage),
    }
}

#[cfg(test)]
#[path = "cli_user_tests.rs"]
mod tests;
