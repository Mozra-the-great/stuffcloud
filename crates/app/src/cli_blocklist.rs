//! `stuffcloud-app blocklist ...`: what no site may have, as the operator (H-11, #55, ADR 0084). The same documents, rules and audit rows as the
//! API ([`crate::blocklist`]). An entry has `*` and spaces in it, so a shell needs quotes around it.

use std::io::Read;

use stuffcloud_core::blocklist::{BlocklistQuery, PARAMETERS};
use stuffcloud_core::list_query::Parameter;
use stuffcloud_db::Preconditions;

use crate::blocklist;
use crate::cli::{CommandError, Opener, json, operator_context};
use crate::cli_reports::{failed, options};
use crate::cli_settings::{self, document, mark};
use crate::cli_user::arguments;
use crate::resource::parse_document;
use crate::sites::site_id;

/// Runs a `blocklist` command; the answer is the document of the API as JSON.
pub(crate) fn work(
    open: &Opener<'_>,
    args: &[String],
    input: &mut dyn Read,
) -> Result<String, CommandError> {
    let known: &[Parameter] = if args.first().is_some_and(|word| word == "put") {
        &cli_settings::PARAMETERS
    } else {
        &PARAMETERS
    };
    let args = arguments(args, known).ok_or(CommandError::Usage)?;
    let (none, ctx) = (Preconditions::default(), operator_context(args.dry_run));
    match (args.words.as_slice(), args.filters.as_slice(), args.dry_run) {
        (["list"], filters, false) => {
            let mut query = BlocklistQuery::default();
            options(filters, |name, value| query.set(name, value))?;
            json(&blocklist::list(&(open.read)()?, &query).map_err(failed)?)
        }
        (["get", entry], [], false) => {
            json(&blocklist::read(&(open.read)()?, entry).map_err(failed)?)
        }
        (["put", entry], filters, _) => {
            let managed = mark(filters)?;
            let body = parse_document(&document(input)?).map_err(failed)?;
            let written = blocklist::put(&(open.write)()?, entry, &body, managed, &none, &ctx);
            json(&written.map_err(failed)?)
        }
        (["remove", entry], [], _) => {
            json(&blocklist::delete(&(open.write)()?, entry, &none, &ctx).map_err(failed)?)
        }
        (["remove-site", site], [], _) => {
            let site = site_id(site).map_err(failed)?;
            json(&blocklist::allow_site(&(open.write)()?, site, &ctx).map_err(failed)?)
        }
        _ => Err(CommandError::Usage),
    }
}

#[cfg(test)]
#[path = "cli_blocklist_tests.rs"]
mod tests;
