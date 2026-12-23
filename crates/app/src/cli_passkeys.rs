//! `stuffcloud-app passkey ...`: the passkeys of any account, as the operator with a shell on the
//! host (A-04, ADR 0031): the documents of the API as JSON. A passkey cannot be added here: that
//! takes the browser and the authenticator of the person. A write needs an account, and an instance
//! that has one is past its bootstrap, so none of these asks for it (as `2fa-reset`).

use stuffcloud_core::account::Login;
use stuffcloud_core::body::Writable;
use stuffcloud_core::passkey::{PasskeySpec, RelyingParty};
use stuffcloud_db::{Database, Preconditions, User};

use super::{
    Arguments, CommandError, Environment, config, json, open_database, open_for_writing,
    operator_context, problem_text,
};
use crate::passkeys;
use crate::problem::Problem;

/// The work of a passkey command: the answer as text.
pub(super) fn work<E: Environment + ?Sized>(
    env: &E,
    args: &Arguments,
) -> Result<String, CommandError> {
    if !args.scopes.is_empty() || args.expires.is_some() {
        return Err(CommandError::Usage);
    }
    let words: Vec<&str> = args.words.iter().map(String::as_str).collect();
    match *words.as_slice() {
        ["list", login] if !args.dry_run => {
            let place = Place::open(env, login)?;
            json(&failing(passkeys::list(
                &place.db,
                &place.user,
                place.rp_id(),
            ))?)
        }
        ["get", login, id] if !args.dry_run => {
            let place = Place::open(env, login)?;
            json(&failing(passkeys::read(
                &place.db,
                &place.user,
                id,
                place.rp_id(),
            ))?)
        }
        ["rename", login, id, name] => {
            let spec = PasskeySpec {
                name: name.to_owned(),
            };
            let invalid = spec.validate();
            if !invalid.is_empty() {
                return Err(problem_text(&Problem::validation(invalid)).into());
            }
            let place = Place::open(env, login)?;
            json(&failing(passkeys::rename(
                &place.db,
                &place.user,
                id,
                &spec,
                &Preconditions::default(),
                &operator_context(args.dry_run),
                place.rp_id(),
            ))?)
        }
        ["delete", login, id] => {
            let place = Place::open(env, login)?;
            json(&failing(passkeys::remove(
                &place.db,
                &place.user,
                id,
                &Preconditions::default(),
                None,
                &operator_context(args.dry_run),
                place.rp_id(),
            ))?)
        }
        _ => Err(CommandError::Usage),
    }
}

/// A problem as the message of a failed command.
fn failing<T>(result: Result<T, Problem>) -> Result<T, CommandError> {
    result.map_err(|problem| problem_text(&problem).into())
}

/// The database, the relying party of the configured app address and the account.
struct Place {
    db: Database,
    party: Option<RelyingParty>,
    user: User,
}

impl Place {
    fn open<E: Environment + ?Sized>(env: &E, login: &str) -> Result<Self, String> {
        let config = config::from_env(env).map_err(|errors| errors.to_string())?;
        let login = Login::parse(login)
            .map_err(|error| format!("{login:?} is not a login name: {error}"))?;
        let db = open_database(env)?;
        let user = db
            .user_by_login(&login)
            .map_err(|error| error.to_string())?
            .ok_or_else(|| format!("no account is named {:?}", login.as_str()))?;
        Ok(Self {
            db,
            party: RelyingParty::of(config.app_url.origin()).ok(),
            user,
        })
    }

    fn rp_id(&self) -> Option<&str> {
        self.party.as_ref().map(RelyingParty::id)
    }
}
