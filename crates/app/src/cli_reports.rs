//! `stuffcloud-app report ...` and `stuffcloud-app site-block ...`: reports about sites and blocked sites, as the operator (H-11, #55,
//! ADR 0082). The same documents, rules and audit rows as the API ([`crate::reports`]), and what the web server serves follows at once.
//!
//! The note of a report is a text of a stranger. `edge` and the app let no control character and no direction mark through
//! (`stuffcloud_core::site_report`), so it cannot do anything to the terminal.

use std::io::Read;

use stuffcloud_core::list_query::ListQueryError;
use stuffcloud_core::moderation::{BLOCK_PARAMETERS, BlockQuery, CASE_PARAMETERS, CaseQuery};
use stuffcloud_core::session::Role;
use stuffcloud_db::Preconditions;

use crate::accounts::action_of;
use crate::cli::{CommandError, Opener, json, operator_context, problem_text};
use crate::cli_settings::document;
use crate::cli_user::arguments;
use crate::problem::Problem;
use crate::report_files::Intake;
use crate::reports::{self, case_id};
use crate::resource::parse_document;
use crate::site_blocks::{self, site_of};

#[expect(clippy::needless_pass_by_value, reason = "it is what map_err calls")]
pub(crate) fn failed(problem: Problem) -> CommandError {
    CommandError::Failed(problem_text(&problem))
}

/// Hands the options of a list to `set`.
pub(crate) fn options(
    filters: &[(&str, &str)],
    mut set: impl FnMut(&str, &str) -> Result<(), ListQueryError>,
) -> Result<(), CommandError> {
    filters.iter().try_for_each(|(name, value)| {
        set(name, value).map_err(|error| CommandError::Failed(error.to_string()))
    })
}

/// Runs a `report` command; the answer is the document of the API as JSON. `intake` is what the variables of this command say.
pub(crate) fn report(
    open: &Opener<'_>,
    intake: Intake,
    args: &[String],
    input: &mut dyn Read,
) -> Result<String, CommandError> {
    let args = arguments(args, &CASE_PARAMETERS).ok_or(CommandError::Usage)?;
    match (args.words.as_slice(), args.filters.as_slice(), args.dry_run) {
        (["list"], filters, false) => {
            let mut query = CaseQuery::default();
            options(filters, |name, value| query.set(name, value))?;
            json(&reports::list(&(open.read)()?, &query, intake).map_err(failed)?)
        }
        (["get", id], [], false) => {
            let id = case_id(id).map_err(failed)?;
            json(&reports::read(&(open.read)()?, id).map_err(failed)?)
        }
        (["handle", id], [], dry_run) => {
            let id = case_id(id).map_err(failed)?;
            let request = action_of(&document(input)?).map_err(failed)?;
            let (none, ctx) = (Preconditions::default(), operator_context(dry_run));
            let handled = reports::handle(&(open.write)()?, id, &request, &none, &ctx);
            json(&handled.map_err(failed)?)
        }
        (["ban-owner", id], [], dry_run) => {
            let id = case_id(id).map_err(failed)?;
            let request = action_of(&document(input)?).map_err(failed)?;
            let (none, ctx) = (Preconditions::default(), operator_context(dry_run));
            // The operator may do what an admin may, and has no account of their own.
            let by = (Role::Admin, None);
            let banned = reports::ban(&(open.write)()?, id, by, &request, &none, &ctx);
            json(&banned.map_err(failed)?)
        }
        _ => Err(CommandError::Usage),
    }
}

/// Runs a `site-block` command; the answer is the document of the API as JSON.
pub(crate) fn site_block(
    open: &Opener<'_>,
    args: &[String],
    input: &mut dyn Read,
) -> Result<String, CommandError> {
    let args = arguments(args, &BLOCK_PARAMETERS).ok_or(CommandError::Usage)?;
    match (args.words.as_slice(), args.filters.as_slice(), args.dry_run) {
        (["list"], filters, false) => {
            let mut query = BlockQuery::default();
            options(filters, |name, value| query.set(name, value))?;
            json(&site_blocks::blocks(&(open.read)()?, &query).map_err(failed)?)
        }
        (["get", id], [], false) => {
            let db = (open.read)()?;
            let id = site_of(&db, id).map_err(failed)?;
            json(&site_blocks::read(&db, id).map_err(failed)?)
        }
        (["put", id], [], dry_run) => {
            let block = parse_document(&document(input)?).map_err(failed)?;
            let db = (open.write)()?;
            let id = site_of(&db, id).map_err(failed)?;
            let (none, ctx) = (Preconditions::default(), operator_context(dry_run));
            json(&site_blocks::put(&db, id, &block, &none, &ctx).map_err(failed)?)
        }
        (["remove", id], [], dry_run) => {
            let db = (open.write)()?;
            let id = site_of(&db, id).map_err(failed)?;
            let (none, ctx) = (Preconditions::default(), operator_context(dry_run));
            json(&site_blocks::end_block(&db, id, &none, &ctx).map_err(failed)?)
        }
        _ => Err(CommandError::Usage),
    }
}

#[cfg(test)]
#[path = "cli_reports_tests.rs"]
mod tests;
