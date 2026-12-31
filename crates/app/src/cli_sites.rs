//! `stuffcloud-app site ...`: everybody's sites, as the operator (H-05). The same documents, rules and audit rows as the
//! routes for admins ([`crate::sites`]), and what the web server serves follows at once.
//!
//! A password comes as the document of the API on stdin, never as an argument, and changes nothing for its owner but
//! that: whoever knew the old one needs the new one.
//!
//! The files are not here: the storage belongs to the running app, which deletes those of a deleted site within a minute.
//! For the same reason nobody uploads from the host. The API does it with a token, from the host as from anywhere. What `check-archive`
//! says about an archive is what the API would say, with the limits that every account has.

use std::fs::File;

use std::io::Read;

use stuffcloud_core::moderation::AppealRequest;
use stuffcloud_core::site_request::{PARAMETERS, SiteQuery};
use stuffcloud_db::{DbError, Preconditions, SiteTarget, Whose};
use zeroize::Zeroizing;

use crate::accounts::action_of;
use crate::archive_trial;
use crate::cli::{CommandError, Opener, json, operator_context, problem_text};
use crate::cli_settings::document;
use crate::cli_user::arguments;
use crate::config::DEFAULT_MAX_BODY_BYTES;
use crate::edit_links::{host_remove, host_set};
use crate::hosting::site_limits;
use crate::password::Passwords;
use crate::problem::Problem;
use crate::site_passwords::{HostStep, host_step, replace_keys};
use crate::sites::{self, AdminStep, site_id};
use crate::text_reads::{confirm_unread, presume_read};

/// Runs a `site` command; the answer is the document of the API as JSON. `passwords` hashes the password of a site, and is an error
/// when this instance cannot ask for one.
pub(crate) fn work(
    open: &Opener<'_>,
    passwords: &dyn Fn() -> Result<Passwords, String>,
    args: &[String],
    input: &mut dyn Read,
) -> Result<String, CommandError> {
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
            let db = (open.read)()?;
            let unread = |error: DbError| failed(Problem::database(&error));
            let limits = site_limits(&db.quotas().map_err(unread)?);
            let settings = db.archive_settings().map_err(unread)?;
            let mut archive = File::open(file)
                .map_err(|error| CommandError::Failed(format!("{file}: {error}")))?;
            return json(&archive_trial::check(&mut archive, limits, &settings).map_err(failed)?);
        }
        (["set-password", id], true, dry_run) => {
            let id = site_id(id).map_err(failed)?;
            let limit = u64::try_from(DEFAULT_MAX_BODY_BYTES).unwrap_or(u64::MAX);
            let mut document = Zeroizing::new(Vec::new());
            let _read = input
                .take(limit)
                .read_to_end(&mut document)
                .map_err(|error| format!("cannot read the document from stdin: {error}"))?;
            let passwords = passwords()?;
            let step = HostStep::Set(id, &document, &passwords);
            let ctx = operator_context(dry_run);
            return json(&host_step(&(open.write)()?, &step, &ctx).map_err(failed)?);
        }
        (["appeal", id], true, dry_run) => {
            // For an owner who asked the operator by another way.
            let id = site_id(id).map_err(failed)?;
            let request: AppealRequest = action_of(&document(input)?).map_err(failed)?;
            let (db, ctx) = ((open.write)()?, operator_context(dry_run));
            let work = |target: SiteTarget<'_>| {
                db.appeal_block(target, Whose::Everybody, &request.text, &ctx)
            };
            return json(&sites::change_anybodys(&db, id, &ctx, work).map_err(failed)?);
        }
        (["remove-password", id], true, dry_run) => {
            let step = HostStep::Remove(site_id(id).map_err(failed)?);
            let ctx = operator_context(dry_run);
            return json(&host_step(&(open.write)()?, &step, &ctx).map_err(failed)?);
        }
        (["set-edit-link", id], true, dry_run) => {
            let id = site_id(id).map_err(failed)?;
            let (db, app) = ((open.write)()?, (open.app)()?);
            return json(&host_set(&db, id, &app, &operator_context(dry_run)).map_err(failed)?);
        }
        (["remove-edit-link", id], true, dry_run) => {
            let id = site_id(id).map_err(failed)?;
            let ctx = operator_context(dry_run);
            return json(&host_remove(&(open.write)()?, id, &ctx).map_err(failed)?);
        }
        (["replace-keys"], true, dry_run) => {
            let _this_instance_has_them = passwords()?;
            let ctx = operator_context(dry_run);
            return json(&replace_keys(&(open.write)()?, &ctx).map_err(failed)?);
        }
        (["settle-texts", "read"], true, dry_run) => {
            let ctx = operator_context(dry_run);
            return json(&presume_read(&(open.write)()?, &ctx).map_err(failed)?);
        }
        (["settle-texts", "unread"], true, dry_run) => {
            let ctx = operator_context(dry_run);
            return json(&confirm_unread(&(open.write)()?, &ctx).map_err(failed)?);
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
pub(crate) mod tests;
