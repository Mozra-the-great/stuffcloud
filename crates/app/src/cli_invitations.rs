//! `stuffcloud-app invitation ...`: invitations, as the operator (A-03, A-09). The same documents and
//! rules as the API ([`crate::invitations`]); an invitation of the operator has no maker, so the
//! demotion of an admin does not take it along.

use stuffcloud_core::account::InvitationRequest;
use stuffcloud_core::body::Action;
use stuffcloud_core::list_query::Parameter;

use crate::cli::{CommandError, Opener, json, problem_text};
use crate::cli_user::arguments;
use crate::invitations::{invite, pending, revoke};
use crate::problem::Problem;
use crate::state::{Clock, SystemClock};

/// The options of `create`: the fields of the request.
const PARAMETERS: [Parameter; 2] = [
    Parameter::new("email", "the only e-mail address that may use it"),
    Parameter::new("hours", "how long it lasts"),
];

/// The request document that the options stand for.
fn form(filters: &[(&str, &str)]) -> Result<InvitationRequest, CommandError> {
    let mut form = InvitationRequest::default();
    for (name, value) in filters {
        if *name == "email" {
            form.email = Some((*value).to_owned());
        } else {
            form.expires_in_hours = Some(
                value
                    .parse()
                    .map_err(|_not_a_number| format!("{value:?} is not a number of hours"))?,
            );
        }
    }
    let invalid = form.validate();
    if invalid.is_empty() {
        Ok(form)
    } else {
        Err(problem_text(&Problem::validation(invalid)).into())
    }
}

/// Runs an `invitation` command. `list` and `create` answer with the document of the API as JSON.
pub(crate) fn work(open: &Opener<'_>, args: &[String]) -> Result<String, CommandError> {
    let args = arguments(args, &PARAMETERS).ok_or(CommandError::Usage)?;
    let failed = |problem| CommandError::Failed(problem_text(&problem));
    let now = SystemClock.now_millis();
    match (args.words.as_slice(), args.filters.as_slice(), args.dry_run) {
        (["list"], [], false) => json(&pending(&(open.read)()?, now).map_err(failed)?),
        (["create"], filters, false) => {
            let form = form(filters)?;
            json(&invite(&(open.write)()?, &(open.app)()?, &form, None, now).map_err(failed)?)
        }
        (["revoke", id], [], false) => {
            revoke(&(open.write)()?, id, None, now).map_err(failed)?;
            Ok(format!("invitation {id} is revoked"))
        }
        _ => Err(CommandError::Usage),
    }
}

#[cfg(test)]
#[path = "cli_invitations_tests.rs"]
mod tests;
