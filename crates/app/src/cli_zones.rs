//! `stuffcloud-app zone ...`: the zones, as the operator (H-02). The same documents, rules and audit rows as the API
//! ([`crate::zones`], [`crate::held_names`]); a document comes on stdin. The operator has no entity tags: a `put` or
//! `delete` replaces whatever is there now, also what an admin wrote a moment ago.

use std::io::Read;

use stuffcloud_core::held_name::{self, HeldNameQuery};
use stuffcloud_db::Preconditions;

use crate::cli::{CommandError, Opener, json, operator_context, problem_text};
use crate::cli_settings::{PARAMETERS, document, mark};
use crate::cli_user::arguments;
use crate::held_names;
use crate::problem::Problem;
use crate::resource::parse_document;
use crate::zones::{self, ZoneRequest};

/// `zone held-names <domain>`.
fn held(open: &Opener<'_>, args: &[String]) -> Result<String, CommandError> {
    let args = arguments(args, &held_name::PARAMETERS).ok_or(CommandError::Usage)?;
    let (["held-names", domain], false) = (args.words.as_slice(), args.dry_run) else {
        return Err(CommandError::Usage);
    };
    let mut query = HeldNameQuery::default();
    for (name, value) in &args.filters {
        query
            .set(name, value)
            .map_err(|error| CommandError::Failed(error.to_string()))?;
    }
    let now = operator_context(false).now;
    json(
        &held_names::list(&(open.read)()?, domain, &query, now)
            .map_err(|problem| CommandError::Failed(problem_text(&problem)))?,
    )
}

/// Runs a `zone` command; the answer is the document of the API as JSON.
pub(crate) fn work(
    open: &Opener<'_>,
    args: &[String],
    input: &mut dyn Read,
) -> Result<String, CommandError> {
    if args.first().is_some_and(|verb| verb == "held-names") {
        return held(open, args);
    }
    let args = arguments(args, &PARAMETERS).ok_or(CommandError::Usage)?;
    let failed = |problem: Problem| CommandError::Failed(problem_text(&problem));
    let managed = mark(&args.filters)?;
    let ctx = operator_context(args.dry_run);
    let preconditions = Preconditions::default();
    let app = (open.app)();
    let request = |domain| -> Result<ZoneRequest<'_>, CommandError> {
        Ok(ZoneRequest {
            domain,
            app_host: app.as_ref().map_err(Clone::clone)?.host(),
            preconditions: &preconditions,
            ctx: &ctx,
        })
    };
    match (args.words.as_slice(), managed, args.dry_run) {
        (["list"], None, false) => {
            let app = app?;
            json(&zones::list(&(open.read)()?, app.host(), ctx.now).map_err(failed)?)
        }
        (["get", domain], None, false) => {
            let app = app?;
            json(&zones::read(&(open.read)()?, domain, app.host(), ctx.now).map_err(failed)?)
        }
        (["put", domain], managed, _) => {
            let zone = parse_document(&document(input)?).map_err(failed)?;
            let request = request(domain)?;
            json(&zones::put(&(open.write)()?, &request, &zone, managed).map_err(failed)?)
        }
        (["delete", domain], None, _) => {
            let request = request(domain)?;
            json(&zones::delete(&(open.write)()?, &request).map_err(failed)?)
        }
        (["release-name", domain, name], None, _) => {
            json(&held_names::release(&(open.write)()?, domain, name, &ctx).map_err(failed)?)
        }
        _ => Err(CommandError::Usage),
    }
}

#[cfg(test)]
#[path = "cli_zones_tests.rs"]
mod tests;
