//! `stuffcloud-app usage ...`: what the accounts use and the room on the disk, as the operator. The same documents as the API
//! ([`crate::account_usage`]).

use stuffcloud_core::account_usage::{PARAMETERS, UsageQuery};

use crate::account_usage;
use crate::cli::{CommandError, Opener, json, operator_context, problem_text};
use crate::cli_user::arguments;
use crate::config::{self, Environment};
use crate::hosting::Hosting;

/// `usage list`.
pub(crate) fn list(open: &Opener<'_>, args: &[String]) -> Result<String, CommandError> {
    let args = arguments(args, &PARAMETERS).ok_or(CommandError::Usage)?;
    if !args.words.is_empty() || args.dry_run {
        return Err(CommandError::Usage);
    }
    let mut query = UsageQuery::default();
    for (name, value) in &args.filters {
        query
            .set(name, value)
            .map_err(|error| CommandError::Failed(error.to_string()))?;
    }
    json(
        &account_usage::list(&(open.read)()?, &query, operator_context(false).now)
            .map_err(|problem| CommandError::Failed(problem_text(&problem)))?,
    )
}

/// `usage disk`. It needs no database, and it does not open the store: that belongs to the running app.
pub(crate) fn disk<E: Environment + ?Sized>(env: &E) -> Result<String, CommandError> {
    let config = config::from_env(env).map_err(|errors| errors.to_string())?;
    let hosting = Hosting::new(config.sites_dir).with_reserve(config.sites_reserve_bytes);
    json(&account_usage::disk(&hosting, hosting.free_of_disk()))
}

#[cfg(test)]
#[path = "cli_usage_tests.rs"]
mod tests;
