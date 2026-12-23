//! `stuffcloud-app secrets ...` (#152): the keys and the state of the write-only secrets, as the
//! operator. A value is never entered here: it is set through the API (or refers to a deployment
//! variable), so none can end up in the arguments or the history of a shell.

use std::io::Write;

use super::{
    CommandError, EXIT_FAILURE, EXIT_OK, Environment, json, open_database, operator_context,
    report, usage,
};
use crate::problem::Problem;
use crate::secrets::{Stored, Vault, foreign_plain_totp, generate_key, rewrap, status};

/// What a rewrap says when the file could not be cleaned.
const PLAIN_TEXT_LEFT: &str = "every secret is encrypted, but the database file may still hold the old plain text of TOTP secrets (the file was in use, or the disk is full); run the command again";

/// What a command prints: the text for stdout and, for a rewrap that left something behind, a
/// sentence for stderr (then the command fails).
type Answer = (String, Option<String>);

/// Runs the command and prints its answer.
pub(super) fn command<E: Environment + ?Sized>(
    env: &E,
    args: &[String],
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> u8 {
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    let answer = match *words.as_slice() {
        ["generate-key", id] => new_key(id),
        ["status"] => show_status(env),
        ["rewrap"] => run_rewrap(env, false),
        ["rewrap", "--dry-run"] => run_rewrap(env, true),
        _ => Err(CommandError::Usage),
    };
    match answer {
        Ok((text, complaint)) => {
            report(out, &text);
            if let Some(complaint) = complaint {
                report(err, &complaint);
                EXIT_FAILURE
            } else {
                EXIT_OK
            }
        }
        Err(CommandError::Usage) => usage(err),
        Err(CommandError::Failed(message)) => {
            report(err, &message);
            EXIT_FAILURE
        }
    }
}

/// A fresh line for the key file. Nothing is stored and no configuration is read.
fn new_key(id: &str) -> Result<Answer, CommandError> {
    match generate_key(id) {
        Ok(Some(line)) => Ok((line.to_string(), None)),
        Ok(None) => Err(CommandError::Failed(
            "a key id has 1 to 32 of the characters a-z, 0-9 and '-'".to_owned(),
        )),
        Err(error) => Err(CommandError::Failed(format!("no random bytes: {error}"))),
    }
}

/// The document of `GET /api/v1/admin/secrets`, and what is wrong with the key.
fn show_status<E: Environment + ?Sized>(env: &E) -> Result<Answer, CommandError> {
    let stored = Stored::read(&open_database(env)?)
        .map_err(|error| CommandError::Failed(format!("cannot read the secrets: {error}")))?;
    let vault = Vault::from_env(env);
    Ok((
        json(&status(&vault, &stored))?,
        vault.problem().map(str::to_owned),
    ))
}

/// The document of `POST /api/v1/admin/secrets/rewrap`.
fn run_rewrap<E: Environment + ?Sized>(env: &E, dry_run: bool) -> Result<Answer, CommandError> {
    let db = open_database(env)?;
    let vault = Vault::from_env(env);
    if let Some(problem) = vault.problem() {
        return Err(CommandError::Failed(problem.to_owned()));
    }
    // Before the rewrap: afterwards these rows look like all others.
    let foreign = foreign_plain_totp(&db)
        .map_err(|error| CommandError::Failed(format!("cannot read the secrets: {error}")))?;
    let result = rewrap(&db, &vault, &operator_context(dry_run))
        .map_err(|error| CommandError::Failed(super::problem_text(&Problem::from(error))))?;
    let mut complaints: Vec<String> = foreign.into_iter().collect();
    if result.failed > 0 {
        complaints.push(format!(
            "{} stored secret(s) could not be opened and are unchanged: configure the key they were encrypted under. Before you enter one again, check the settings it belongs to (for the SMTP password host, port and security): somebody may have changed them, and the new one is sent to that server. See: stuffcloud-app secrets status",
            result.failed
        ));
    } else if result.plain_text_in_file && !dry_run {
        complaints.push(PLAIN_TEXT_LEFT.to_owned());
    }
    let complaint = (!complaints.is_empty()).then(|| complaints.join("\n"));
    Ok((json(&result)?, complaint))
}

#[cfg(test)]
#[path = "cli_secrets_tests.rs"]
mod tests;
