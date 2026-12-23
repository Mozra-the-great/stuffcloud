//! `stuffcloud-app audit list ...`: the audit log, as the operator reads it (A-09, ADR 0035). The
//! same document and filters as the API ([`crate::audit_api`]), but it looks on until it has found
//! something: here nobody waits for the connection.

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
    let db = (open.read)()?;
    loop {
        let page = audit_api::list(&db, &query)
            .map_err(|problem| CommandError::Failed(problem_text(&problem)))?;
        if page.next.is_none() || !page.entries.is_empty() {
            return json(&page);
        }
        query.after = page.next;
    }
}

#[cfg(test)]
#[path = "cli_audit_tests.rs"]
mod tests;
