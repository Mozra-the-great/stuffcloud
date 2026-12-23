//! `stuffcloud-app audit list ...`: the audit log, as the operator reads it (A-09, ADR 0035). The
//! same document and filters as the API ([`crate::audit_api`]).

use stuffcloud_core::audit::{AuditQuery, PARAMETERS};

use crate::audit_api;
use crate::cli::{CommandError, Opener, json, problem_text};
use crate::cli_user::arguments;

/// Runs an `audit` command; the answer is the document of the API as JSON.
pub(crate) fn work(open: &Opener<'_>, args: &[String]) -> Result<String, CommandError> {
    let args = arguments(args, &PARAMETERS).ok_or(CommandError::Usage)?;
    if args.words != ["list"] || args.dry_run {
        return Err(CommandError::Usage);
    }
    let mut query = AuditQuery::default();
    for (name, value) in args.filters {
        query
            .set(name, value)
            .map_err(|error| CommandError::Failed(error.to_string()))?;
    }
    let page = audit_api::list(&(open.read)()?, &query)
        .map_err(|problem| CommandError::Failed(problem_text(&problem)))?;
    json(&page)
}

#[cfg(test)]
#[path = "cli_audit_tests.rs"]
mod tests;
