//! `stuffcloud-app site ...`: everybody's sites, as the operator (H-05). The same documents, rules and audit rows as the
//! routes for admins ([`crate::sites`]), and what the web server serves follows at once.
//!
//! The files are not here: the storage belongs to the running app, which deletes those of a deleted site within a minute.
//! For the same reason nobody uploads from the host. The API does it with a token, from the host as from anywhere. What `check-archive`
//! says about an archive is what the API would say, with the limits that every account has.

use std::fs::File;

use stuffcloud_core::site_request::{PARAMETERS, SiteQuery};
use stuffcloud_db::{Preconditions, Whose};

use crate::archive_trial;
use crate::cli::{CommandError, Opener, json, operator_context, problem_text};
use crate::cli_user::arguments;
use crate::hosting::site_limits;
use crate::problem::Problem;
use crate::sites::{self, AdminStep, site_id};

/// Runs a `site` command; the answer is the document of the API as JSON.
pub(crate) fn work(open: &Opener<'_>, args: &[String]) -> Result<String, CommandError> {
    let args = arguments(args, &PARAMETERS).ok_or(CommandError::Usage)?;
    let failed = |problem: Problem| CommandError::Failed(problem_text(&problem));
    let step = match (args.words.as_slice(), args.filters.is_empty(), args.dry_run) {
        (["list"], _, false) => {
            let mut query = SiteQuery::default();
            for (name, value) in &args.filters {
                query
                    .set(name, value)
                    .map_err(|error| CommandError::Failed(error.to_string()))?;
            }
            let list = sites::list(&(open.read)()?, Whose::Everybody, &query, true);
            return json(&list.map_err(failed)?);
        }
        (["get", id], true, false) => {
            let id = site_id(id).map_err(failed)?;
            return json(&sites::admin_read(&(open.read)()?, id).map_err(failed)?);
        }
        (["check-archive", file], true, false) => {
            let quotas = (open.read)()?.quotas_for(None);
            let limits = site_limits(&quotas.map_err(|error| failed(Problem::database(&error)))?);
            let mut archive = File::open(file)
                .map_err(|error| CommandError::Failed(format!("{file}: {error}")))?;
            return json(&archive_trial::check(&mut archive, limits).map_err(failed)?);
        }
        (["take-down", id], true, _) => (id, AdminStep::TakeDown),
        (["delete", id], true, _) => (id, AdminStep::Delete),
        _ => return Err(CommandError::Usage),
    };
    let (id, step) = (site_id(step.0).map_err(failed)?, step.1);
    let ctx = operator_context(args.dry_run);
    let none = Preconditions::default();
    json(&sites::admin_step(&(open.write)()?, id, step, &none, &ctx).map_err(failed)?)
}

#[cfg(test)]
#[path = "cli_sites_tests.rs"]
mod tests;
