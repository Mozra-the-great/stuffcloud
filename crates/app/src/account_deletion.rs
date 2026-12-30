//! Deleting the account of a person (A-11, ADR 0045): `DELETE /api/v1/account` by its owner,
//! `DELETE /api/v1/admin/users/{login}` by an admin and `stuffcloud-app user delete <login>` on the host. The
//! rules and what goes live in `stuffcloud_db::account_deletion`.
//!
//! - Both routes are `Requirement::StepUp`: a deletion cannot be undone, so no API token may ask for one, and a
//!   session only right after its owner confirmed it.
//! - `?dry_run=true` answers with what would go, and with the entity tag of the account.
//! - The owner's route deletes only with that tag in `If-Match`. It has no name of the account in its path, so
//!   the tag is what says which one was confirmed: the browser can have another session by then.
//! - While hosting is switched off nobody deletes files, so an account that has any stays (`site-files-remain`, #527). The
//!   setting is fixed for the life of the process, and each request looks at it, not only the dry run. The host command
//!   goes by the variables that it is started with.
//! - `forget` takes what the process remembers of the account (open ceremonies and provider logins, known addresses, counts) and
//!   sends the last mail, in the job of the deletion, so a client that hangs up changes nothing about it. The
//!   host command is another process: there these things run out by themselves, and no mail is sent.

use axum::Json;
use axum::body::Body;
use axum::extract::{Path, State};
use axum::http::{Request, StatusCode};
use axum::response::{IntoResponse, Response};
use serde::Serialize;
use stuffcloud_core::account::{Email, Login};
use stuffcloud_core::etag::Condition;
use stuffcloud_db::{
    Database, DbError, DeletedPerson, PersonDeletion, Preconditions, SiteFiles, WriteContext,
};
use utoipa::ToSchema;

use crate::access::{LAST_ADMIN, OWN_ACCOUNT};
use crate::mail::DeletedJob;
use crate::problem::{Problem, ProblemBody, ProblemKind};
use crate::resource::preconditions;
use crate::sessions::clear_cookies;
use crate::state::AppState;
use crate::token_api::{caller, with_etag, write, write_context};
use crate::tokens::{TokenDocument, cascaded, precondition_failed};

/// What went with an account.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct DeletedData {
    /// The e-mail address of the account, when it had one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub email: Option<String>,
    /// Whether it had a password.
    pub password: bool,
    /// Whether it had an authenticator app.
    pub authenticator_app: bool,
    /// Recovery codes.
    pub recovery_codes: u64,
    /// Passkeys.
    pub passkeys: u64,
    /// Links to identity providers.
    pub identities: u64,
    /// Browser sessions.
    pub sessions: u64,
    /// API tokens: those of the account and what they made, also for other accounts.
    pub tokens: u64,
    /// Pending invitations: those the account or one of its tokens made and, for an admin, those of others for
    /// its address.
    pub invitations: u64,
    /// Password reset links that still worked: the one for the account and those it made for others.
    pub reset_links: u64,
    /// The recorded changes to the ways to log in.
    pub sign_in_changes: u64,
    /// Sites.
    pub sites: u64,
    /// Names the account chose for sites that were published at least 24 hours before their deletion, also for those
    /// it deleted before, and the names of its sites that are blocked. They do not go: nobody can take them until 90 days after their site was deleted.
    pub held_names: u64,
}

/// The answer to the deletion of an account.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct AccountDeleted {
    /// Whether this was a dry run (then nothing was deleted).
    pub dry_run: bool,
    /// The login name of the account. It is free again.
    pub login: String,
    /// The entity tag of the account, for `If-Match` of the deletion that this dry run was for. Only in a dry
    /// run.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub etag: Option<String>,
    /// What went with it (or would go). The rows of the audit log stay until they are old; they name the
    /// account only by a number that leads to nobody any more.
    pub deleted: DeletedData,
    /// The API tokens counted in it, with their owners and scopes; never a secret. Absent when there
    /// are none.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub affected_tokens: Vec<TokenDocument>,
    /// When it was an admin: the login names of the service accounts with more than the role `user`, or with a
    /// live token that has a scope beyond the role. They and their tokens stay, also when this admin made
    /// them. Absent when there are none.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub service_accounts_to_check: Vec<String>,
}

/// Who gets the answer to a deletion.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Reader {
    /// The owner of the account. That somebody else invited its address, which nobody confirmed, is not for them.
    Owner,
    /// An admin or the operator.
    Admin,
}

fn document(
    deleted: &DeletedPerson,
    reader: Reader,
    dry_run: bool,
) -> Result<AccountDeleted, Problem> {
    let of_others = match reader {
        Reader::Owner => 0,
        Reader::Admin => deleted.invitations_for_address,
    };
    let count = |number: usize| u64::try_from(number).unwrap_or(u64::MAX);
    Ok(AccountDeleted {
        dry_run,
        login: deleted.account.user.login.clone(),
        etag: dry_run.then(|| format!("\"{}\"", deleted.account.etag())),
        deleted: DeletedData {
            email: deleted.account.email.clone(),
            password: deleted.account.has_password,
            authenticator_app: deleted.authenticator_app,
            recovery_codes: deleted.recovery_codes,
            passkeys: deleted.passkeys,
            identities: count(deleted.identities.len()),
            sessions: count(deleted.ended.sessions),
            tokens: count(deleted.ended.tokens),
            invitations: count(deleted.ended.invitations.saturating_add(of_others)),
            reset_links: count(deleted.ended.reset_links),
            sign_in_changes: deleted.sign_in_changes,
            sites: deleted.sites,
            held_names: count(deleted.held_names),
        },
        affected_tokens: cascaded(&deleted.revoked)?,
        service_accounts_to_check: deleted.service_accounts_to_check.clone(),
    })
}

/// 409: files of sites of the account would stay behind for good. The same for a person and for a service account.
pub(crate) fn files_remain() -> Problem {
    Problem::with_detail(
        ProblemKind::SiteFilesRemain,
        "files of sites of this account are still on the server, and hosting is switched off, so nobody would delete them; nothing was changed. The operator switches hosting on again (STUFFCLOUD_SITES_DIR), then the account can be deleted; docs/ACCOUNT-DATA.md says how, also when the files are lost",
    )
}

/// The answer to `outcome`, after `done` was told of a deletion that really happened.
fn answer(
    outcome: Result<PersonDeletion, DbError>,
    login: &str,
    reader: Reader,
    dry_run: bool,
    done: impl FnOnce(&DeletedPerson),
) -> Result<AccountDeleted, Problem> {
    let unknown = |detail: String| Problem::with_detail(ProblemKind::NotFound, detail);
    match outcome.map_err(|error| Problem::database(&error))? {
        PersonDeletion::Deleted(deleted) => {
            if !dry_run {
                done(&deleted);
            }
            document(&deleted, reader, dry_run)
        }
        PersonDeletion::NotFound => Err(unknown(format!("no person has the login name {login:?}"))),
        PersonDeletion::ServiceAccount => Err(unknown(format!(
            "{login:?} is a service account; it is deleted as one"
        ))),
        PersonDeletion::PreconditionFailed => Err(precondition_failed()),
        PersonDeletion::LastAdmin => Err(Problem::with_detail(
            ProblemKind::LastAdmin,
            format!(
                "{login:?} is the only active admin with a password; make another person an admin first"
            ),
        )
        .refused_by(LAST_ADMIN)),
        PersonDeletion::OwnAccount => Err(Problem::with_detail(
            ProblemKind::OwnAccount,
            "nobody deletes their own account as an admin; its owner does, with DELETE /api/v1/account",
        )
        .refused_by(OWN_ACCOUNT)),
        PersonDeletion::FilesRemain => Err(files_remain()),
    }
}

/// Deletes the account of a person. `own_id` is the account that sends the request (`None` for the operator's
/// command line); `done` is told of a deletion that really happened.
///
/// # Errors
///
/// 404 (also for a service account), 409 (the last usable admin, the caller's own account; both are
/// marked for the audit log; files that nobody would delete), 412, 500.
pub fn delete_person(
    db: &Database,
    login: &str,
    own_id: Option<i64>,
    preconditions: &Preconditions,
    files: SiteFiles,
    ctx: &WriteContext,
    done: impl FnOnce(&DeletedPerson),
) -> Result<AccountDeleted, Problem> {
    let outcome = match Login::parse(login) {
        Ok(parsed) => db.delete_person(&parsed, own_id, preconditions, files, ctx),
        Err(_not_a_login) => Ok(PersonDeletion::NotFound),
    };
    answer(outcome, login, Reader::Admin, ctx.dry_run, done)
}

/// Forgets what the process remembers of an account that is gone, has its files deleted, and writes to its owner once more.
fn forget(state: &AppState, deleted: &DeletedPerson, now: i64) {
    // The files of its sites wait to be deleted.
    state.hosting().wake();
    let user = &deleted.account.user;
    let email = deleted.account.email.as_deref();
    let throttles = state.accounts().throttles();
    throttles.forget_account(user.id, &user.login, email);
    state.passkeys().ceremonies().forget_account(user.id);
    let flows = state.single_sign_on().flows();
    flows.forget_account(user.id, &deleted.identities);
    let service_accounts = deleted.leaves_service_accounts();
    if service_accounts {
        // The mail may not arrive, or somebody else reads it. The names are in the answer, not here.
        tracing::warn!(
            target: "stuffcloud::security",
            to_check = deleted.service_accounts_to_check.len(),
            token_untold = deleted.service_token_untold,
            "an account was deleted that could manage service accounts: they and their API tokens stay, have a look at them"
        );
    }
    // An address nobody confirmed can belong to anybody: whoever makes and deletes accounts with it must not
    // be able to fill a mailbox.
    let Some(to) = email.and_then(|email| Email::parse(email).ok()) else {
        return;
    };
    if throttles.farewell_attempt(to.as_str(), now).is_none() {
        // Without a mailer, or with a full queue, there is no mail; the deletion does not depend on it.
        let _queued = state.mailer().submit_deleted(DeletedJob {
            user_id: user.id,
            to,
            login: user.login.clone(),
            at: now,
            service_accounts,
        });
    }
}

/// The preconditions of a deletion by the owner. One that is no dry run has to name the account by its tag; `*` names
/// none.
fn naming_the_account(
    preconditions: Preconditions,
    dry_run: bool,
) -> Result<Preconditions, Problem> {
    if dry_run || matches!(preconditions.if_match, Some(Condition::Tags(_))) {
        return Ok(preconditions);
    }
    Err(Problem::with_detail(
        ProblemKind::PreconditionRequired,
        "send the etag of the dry run (?dry_run=true) as If-Match: it says which account you mean",
    ))
}

async fn delete_own_inner(state: &AppState, request: Request<Body>) -> Result<Response, Problem> {
    let (parts, _body) = request.into_parts();
    let user = caller(&parts)?;
    let ctx = write_context(state, &parts)?;
    let dry_run = ctx.dry_run;
    let preconditions = naming_the_account(preconditions(&parts.headers)?, dry_run)?;
    let in_job = state.clone();
    let deleted = write(state, &parts, move |db| {
        let outcome =
            db.delete_own_account(user.id, &preconditions, in_job.hosting().site_files(), &ctx);
        answer(
            outcome,
            &user.login,
            Reader::Owner,
            ctx.dry_run,
            |deleted| {
                forget(&in_job, deleted, ctx.now);
            },
        )
    })
    .await?;
    if let Some(etag) = deleted.etag.clone() {
        return Ok(with_etag(StatusCode::OK, deleted, &etag));
    }
    let mut response = Json(deleted).into_response();
    clear_cookies(&mut response);
    Ok(response)
}

/// `DELETE /api/v1/account`.
#[utoipa::path(
    delete,
    path = "/api/v1/account",
    tag = "account",
    operation_id = "deleteAccount",
    params(
        ("dry_run" = Option<bool>, Query, description = "Report what would go, delete nothing"),
        ("If-Match" = Option<String>, Header, description = "The etag of the dry run: which account to delete. Required unless this is a dry run; * is refused"),
        ("X-CSRF-Token" = Option<String>, Header, description = "The CSRF token from GET /api/v1/auth/session (required for browser sessions)"),
    ),
    responses(
        (status = 200, description = "The account and everything stored about it is gone, for good (or a dry run); both cookies are deleted. A last mail says so when the instance sends mail. Copies in backups are the operator's", body = AccountDeleted,
            headers(("ETag" = String, description = "Only for a dry run: the strong entity tag of the account, for If-Match; the same as etag in the body"))),
        (status = 400, description = "Malformed header or query", body = ProblemBody, content_type = "application/problem+json"),
        (status = 401, description = "Not authenticated", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "The session needs a step-up (step-up-required), the caller is an API token, or the Origin or CSRF check failed", body = ProblemBody, content_type = "application/problem+json"),
        (status = 409, description = "The account is the last usable admin (last-admin), or files of its sites are still on the server while hosting is switched off (site-files-remain); nothing was deleted", body = ProblemBody, content_type = "application/problem+json"),
        (status = 412, description = "If-Match is about another account, or this one has another role or state now; nothing was deleted", body = ProblemBody, content_type = "application/problem+json"),
        (status = 428, description = "Not a dry run, and If-Match does not say which account (precondition-required); nothing was deleted", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn delete_account(State(state): State<AppState>, request: Request<Body>) -> Response {
    delete_own_inner(&state, request)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}

async fn delete_user_inner(
    state: &AppState,
    login: String,
    request: Request<Body>,
) -> Result<Response, Problem> {
    let (parts, _body) = request.into_parts();
    let own_id = caller(&parts)?.id;
    let ctx = write_context(state, &parts)?;
    let preconditions = preconditions(&parts.headers)?;
    let in_job = state.clone();
    let deleted = write(state, &parts, move |db| {
        let done = |deleted: &DeletedPerson| forget(&in_job, deleted, ctx.now);
        let files = in_job.hosting().site_files();
        delete_person(db, &login, Some(own_id), &preconditions, files, &ctx, done)
    })
    .await?;
    Ok(Json(deleted).into_response())
}

/// `DELETE /api/v1/admin/users/{login}`.
#[utoipa::path(
    delete,
    path = "/api/v1/admin/users/{login}",
    tag = "admin",
    operation_id = "deleteUser",
    params(
        ("login" = String, Path, description = "The person's login name"),
        ("dry_run" = Option<bool>, Query, description = "Report what would go, delete nothing"),
        ("If-Match" = Option<String>, Header, description = "Delete only if the current ETag matches"),
        ("X-CSRF-Token" = Option<String>, Header, description = "The CSRF token from GET /api/v1/auth/session (required for browser sessions)"),
    ),
    responses(
        (status = 200, description = "The account and everything stored about it is gone, for good (or a dry run). Its login name is free again. Service accounts stay: service_accounts_to_check names those to look at when it was an admin", body = AccountDeleted),
        (status = 400, description = "Malformed header or query", body = ProblemBody, content_type = "application/problem+json"),
        (status = 401, description = "Not authenticated", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "The account lacks the permission admin:users:write, the session needs a step-up (step-up-required), the caller is an API token, or the Origin or CSRF check failed", body = ProblemBody, content_type = "application/problem+json"),
        (status = 404, description = "No person has this login name", body = ProblemBody, content_type = "application/problem+json"),
        (status = 409, description = "It is the last usable admin (last-admin), the caller's own account (own-account), or files of its sites are still on the server while hosting is switched off (site-files-remain); nothing was deleted", body = ProblemBody, content_type = "application/problem+json"),
        (status = 412, description = "If-Match failed", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn delete_user(
    State(state): State<AppState>,
    Path(login): Path<String>,
    request: Request<Body>,
) -> Response {
    delete_user_inner(&state, login, request)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}

#[cfg(test)]
mod tests {
    use std::io;
    use std::sync::{Arc, Mutex};

    use stuffcloud_core::session::{Role, UserKind};
    use stuffcloud_db::{NewAccount, Registration};
    use tracing_subscriber::fmt::MakeWriter;

    use super::*;
    use crate::config::{LogFormat, LogLevel};
    use crate::mail::Mailer;
    use crate::state::tests::{accounts, state_with_mailer};

    #[derive(Debug, Clone, Default)]
    struct Log(Arc<Mutex<Vec<u8>>>);

    impl io::Write for Log {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(bytes);
            Ok(bytes.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    impl MakeWriter<'_> for Log {
        type Writer = Self;

        fn make_writer(&self) -> Self {
            self.clone()
        }
    }

    impl Log {
        fn text(&self) -> String {
            String::from_utf8(self.0.lock().unwrap().clone()).unwrap()
        }
    }

    /// #445: without an address there is no mail, and the audit log was all that was left of it. No other unit test
    /// reaches that line, so none without a subscriber can hide it (`tests/callsite_interest.rs`).
    #[test]
    fn service_accounts_that_stay_are_in_the_log_without_a_name() {
        let log = Log::default();
        let _capture = tracing::subscriber::set_default(crate::telemetry::subscriber(
            LogLevel::Warn,
            LogFormat::Text,
            log.clone(),
        ));
        let state = state_with_mailer(accounts(), Mailer::disabled());
        let db = state.database();
        let ctx = WriteContext {
            now: 5,
            actor: None,
            dry_run: false,
        };
        let delete = |name: &str| {
            let account = NewAccount {
                login: &Login::parse(name).unwrap(),
                email: None,
                role: Role::Admin,
                password_hash: "stored-password",
            };
            let Registration::Created(user) = db.register(&account, None, 1).unwrap() else {
                panic!("the account was not created");
            };
            let PersonDeletion::Deleted(gone) = db
                .delete_own_account(user.id, &Preconditions::default(), SiteFiles::Go, &ctx)
                .unwrap()
            else {
                panic!("the account was not deleted");
            };
            forget(&state, &gone, ctx.now);
        };
        let root = NewAccount {
            login: &Login::parse("root").unwrap(),
            email: None,
            role: Role::Admin,
            password_hash: "stored-password",
        };
        assert!(matches!(
            db.register(&root, None, 1).unwrap(),
            Registration::Created(_)
        ));
        delete("wanda");
        assert_eq!(log.text(), "");
        let _robot = db
            .create_user("robot", UserKind::Service, Role::Admin, None, 1)
            .unwrap();
        delete("wendy");
        let text = log.text();
        assert_eq!(text.matches("they and their API tokens stay").count(), 1);
        assert!(text.contains("to_check=1"), "{text}");
        assert!(text.contains("token_untold=false"), "{text}");
        assert!(!text.contains("wendy") && !text.contains("robot"), "{text}");
    }
}
