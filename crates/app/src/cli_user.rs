//! `stuffcloud-app user ...`: the accounts of persons, as the operator (A-09, ADR 0033). The same
//! documents and rules as the API ([`crate::admin_accounts`]), except that the operator has no
//! account and so no own one to protect; the last usable admin stays here too.

use std::io::Write;

use stuffcloud_core::admin_account::{AccountQuery, AccountState, AdminAccountSpec, PARAMETERS};
use stuffcloud_core::list_query::Parameter;
use stuffcloud_core::provider_only::AccountSignIn;
use stuffcloud_core::session::Role;
use stuffcloud_db::Preconditions;

use crate::account_data::Piece;
use crate::admin_accounts;
use crate::cli::{CommandError, Opener, json, operator_context, problem_text};
use crate::{account_data, account_deletion, account_sign_in};

/// The arguments of a command with a list: words, the filters of the list and `--dry-run`.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Arguments<'a> {
    pub(crate) words: Vec<&'a str>,
    /// The options named like the parameters of the list, with their values, each at most once.
    pub(crate) filters: Vec<(&'a str, &'a str)>,
    pub(crate) dry_run: bool,
}

/// Splits arguments into words and options; `None` for an unknown or repeated option or one without
/// its value. The options are `--dry-run` and one for each of `parameters`.
pub(crate) fn arguments<'a>(args: &'a [String], parameters: &[Parameter]) -> Option<Arguments<'a>> {
    let mut parsed = Arguments::default();
    let mut rest = args.iter().map(String::as_str);
    while let Some(arg) = rest.next() {
        let Some(name) = arg.strip_prefix("--") else {
            parsed.words.push(arg);
            continue;
        };
        if name == "dry-run" {
            parsed.dry_run = true;
            continue;
        }
        let known = parameters.iter().any(|parameter| parameter.name == name);
        if !known || parsed.filters.iter().any(|(given, _value)| *given == name) {
            return None;
        }
        parsed.filters.push((name, rest.next()?));
    }
    Some(parsed)
}

/// Runs a `user` command; the answer is the document of the API as JSON.
pub(crate) fn work(open: &Opener<'_>, args: &[String]) -> Result<String, CommandError> {
    let args = arguments(args, &PARAMETERS).ok_or(CommandError::Usage)?;
    let failed = |problem| CommandError::Failed(problem_text(&problem));
    match (args.words.as_slice(), args.filters.as_slice(), args.dry_run) {
        (["list"], filters, false) => {
            let mut query = AccountQuery::default();
            for (name, value) in filters {
                query
                    .set(name, value)
                    .map_err(|error| CommandError::Failed(error.to_string()))?;
            }
            json(
                &admin_accounts::list(&(open.read)()?, &query, operator_context(false).now)
                    .map_err(failed)?,
            )
        }
        (["get", login], [], false) => json(
            &admin_accounts::read(&(open.read)()?, login, operator_context(false).now)
                .map_err(failed)?,
        ),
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
        (["delete", login], [], dry_run) => json(
            &account_deletion::delete_person(
                &(open.write)()?,
                login,
                None,
                &Preconditions::default(),
                (open.site_files)()?,
                &operator_context(dry_run),
                |_deleted| (),
            )
            .map_err(failed)?,
        ),
        (["allow-reset-links", login], [], dry_run) => json(
            &admin_accounts::allow_reset_links(&(open.write)()?, login, &operator_context(dry_run))
                .map_err(failed)?,
        ),
        (["release", login], [], dry_run) => json(
            &admin_accounts::release_factor(
                &(open.write)()?,
                login,
                None,
                &operator_context(dry_run),
            )
            .map_err(failed)?,
        ),
        (["sign-in", login], [], false) => {
            let now = operator_context(false).now;
            json(&account_sign_in::read(&(open.read)()?, login, now).map_err(failed)?)
        }
        (["sign-in", login, way], [], dry_run) => {
            let provider_only = match *way {
                "provider-only" => true,
                "any" => false,
                other => {
                    return Err(CommandError::Failed(format!(
                        "{other:?} is not a way to log in (any or provider-only)"
                    )));
                }
            };
            json(
                &account_sign_in::put(
                    &(open.write)()?,
                    login,
                    AccountSignIn { provider_only },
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

/// `user export <login>`: the copy of the account, written while it is read. The document says that the files of its sites are
/// not in it.
pub(crate) fn export(
    open: &Opener<'_>,
    login: &str,
    out: &mut dyn Write,
) -> Result<(), CommandError> {
    let failed = |problem| CommandError::Failed(problem_text(&problem));
    let db = (open.write)()?;
    let mut pieces =
        account_data::begin_for(&db, login, &operator_context(false)).map_err(failed)?;
    while let Piece::Text(text) = pieces.next_piece(&db).map_err(failed)? {
        out.write_all(text.as_bytes())
            .map_err(|error| format!("the copy is not complete: {error}"))?;
    }
    writeln!(out).map_err(|error| format!("the copy is not complete: {error}"))?;
    Ok(())
}

#[cfg(test)]
#[path = "cli_user_tests.rs"]
mod tests;
