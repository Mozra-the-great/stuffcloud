//! How a person logs in: with whatever the account has, or through the sign-in provider only (#526, ADR 0081).
//!
//! - `GET` / `PUT /api/v1/admin/users/{login}/sign-in` (`admin:users:read|write`), as `stuffcloud-app user sign-in <login>
//!   [any|provider-only]` on the host. Every person has the resource, so there is nothing to create or to delete. A `PUT` is
//!   `Requirement::StepUp`, like the role and the state: lifting the restriction opens ways into the account again.
//! - The rules that hold in every order of writes live in `stuffcloud_db::provider_only`.
//!
//! For how long such an account can be used after its last login through the provider is the settings group `provider-only`.

use axum::body::Body;
use axum::extract::{Path, State};
use axum::http::{Request, StatusCode};
use axum::response::{IntoResponse, Response};
use serde::Serialize;
use serde_json::Value;
use stuffcloud_core::account::Login;
use stuffcloud_core::body::Writable;
use stuffcloud_core::provider_only::{AccountSignIn, ProviderAccess};
use stuffcloud_db::{
    AccountDetails, Database, Preconditions, RemovedWays, SignInWrite, WriteContext, sign_in_etag,
};
use utoipa::ToSchema;

use crate::access::{LAST_ADMIN, OWN_ACCOUNT};
use crate::problem::{Problem, ProblemBody, ProblemKind};
use crate::resource::{
    FieldChange, WriteChange, diff, parse_document, preconditions, read_body, require_json, rfc3339,
};
use crate::state::AppState;
use crate::token_api::{caller, run, with_etag, write, write_context, written_response};
use crate::tokens::{TokenDocument, cascaded, precondition_failed};

/// How one person logs in, below `/api/v1`.
pub const USER_SIGN_IN_PATH: &str = "/admin/users/{login}/sign-in";

/// The read-only part of how a person logs in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct AccountSignInMeta {
    /// The strong entity tag, exactly as in the `ETag` header (with quotes).
    pub etag: String,
    /// The login name.
    pub login: String,
    /// Since when the account logs in through the provider only (RFC 3339, UTC); absent when it does not have to.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub since: Option<String>,
    /// Until when it can be used without another login through the provider (RFC 3339, UTC): its sessions end then and its API tokens
    /// wait. A time that has passed: they do. Absent when it does not have to log in there, or has not done so yet.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub access_until: Option<String>,
}

/// How a person logs in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct AccountSignInDocument {
    /// The writable fields.
    #[serde(flatten)]
    pub body: AccountSignIn,
    /// Read-only facts; ignored when the document is sent back with `PUT`.
    pub meta: AccountSignInMeta,
}

/// The ways to log in that a restriction to the provider removes for good. Lifting it gives none of them back.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
pub struct RemovedSignInWays {
    /// Whether it had a password.
    pub password: bool,
    /// Whether it had an active authenticator app.
    pub authenticator: bool,
    /// How many recovery codes were left.
    pub recovery_codes: u64,
    /// How many passkeys it had.
    pub passkeys: u64,
    /// Whether a password reset link for it still worked.
    pub reset_link: bool,
}

impl From<RemovedWays> for RemovedSignInWays {
    fn from(removed: RemovedWays) -> Self {
        Self {
            password: removed.password,
            authenticator: removed.authenticator,
            recovery_codes: count(removed.recovery_codes),
            passkeys: count(removed.passkeys),
            reset_link: removed.reset_link,
        }
    }
}

/// The answer to a write of how a person logs in.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
pub struct AccountSignInWritten {
    /// What happened: `updated` or `unchanged`.
    pub result: WriteChange,
    /// Whether this was a dry run (then nothing was changed).
    pub dry_run: bool,
    /// Every field that changed (or would change).
    pub diff: Vec<FieldChange>,
    /// What the restriction removed (or would remove).
    pub removed: RemovedSignInWays,
    /// How many browser sessions of the account ended (or would end).
    pub ended_sessions: u64,
    /// How many live API tokens of the account wait after the write until the person logs in through the provider. They are not revoked.
    pub waiting_tokens: u64,
    /// How many live API tokens of the account go on after the restriction is lifted, because they did not wait (or would): from then on
    /// they work until their own end, or without one, whether the person logs in through the provider or not. 0 for every other write.
    pub continuing_tokens: u64,
    /// The live API tokens that were revoked (or would be), with what they made: only when the restriction is lifted while they waited,
    /// so that none works again that nobody logged in for. Never a secret. Absent when there are none.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub affected_tokens: Vec<TokenDocument>,
    /// Whether the settings group `second-factor` asked a second factor of the account, which it no longer does: whether the person needs
    /// one is decided at the provider from now on (ADR 0077).
    pub second_factor_left_to_provider: bool,
    /// How the person logs in after the write.
    pub resource: AccountSignInDocument,
}

fn count(number: usize) -> u64 {
    u64::try_from(number).unwrap_or(u64::MAX)
}

/// Until when an account can be used, as the documents say it at `now`.
///
/// # Errors
///
/// An internal problem for a corrupt timestamp.
pub(crate) fn access_until(
    access: Option<ProviderAccess>,
    now: i64,
) -> Result<Option<String>, Problem> {
    access
        .and_then(|access| access.until(now))
        .map(rfc3339)
        .transpose()
}

fn spec(account: &AccountDetails) -> AccountSignIn {
    AccountSignIn {
        provider_only: account.provider_access.is_some(),
    }
}

fn document(account: &AccountDetails, now: i64) -> Result<AccountSignInDocument, Problem> {
    Ok(AccountSignInDocument {
        body: spec(account),
        meta: AccountSignInMeta {
            etag: format!("\"{}\"", sign_in_etag(account)),
            login: account.user.login.clone(),
            since: account
                .provider_access
                .map(|access| rfc3339(access.since))
                .transpose()?,
            access_until: access_until(account.provider_access, now)?,
        },
    })
}

fn not_found(login: &str) -> Problem {
    Problem::with_detail(
        ProblemKind::NotFound,
        format!("no person has the login name {login:?}"),
    )
}

/// How a person logs in, at `now`.
///
/// # Errors
///
/// 404 (also for a service account), 500.
pub(crate) fn read(db: &Database, login: &str, now: i64) -> Result<AccountSignInDocument, Problem> {
    let parsed = Login::parse(login).map_err(|_not_a_login| not_found(login))?;
    let account = db
        .person(&parsed)
        .map_err(|error| Problem::database(&error))?
        .ok_or_else(|| not_found(login))?;
    document(&account, now)
}

/// Restricts a person to the login through the provider, or lifts that. `own_id` is the account that asks (`None` for the operator's
/// command line).
///
/// # Errors
///
/// 404 (also for a service account), 409 (the last admin with a password, the caller's own account, an account that is not linked with
/// the provider), 412, 500.
pub(crate) fn put(
    db: &Database,
    login: &str,
    wanted: AccountSignIn,
    own_id: Option<i64>,
    preconditions: &Preconditions,
    ctx: &WriteContext,
) -> Result<AccountSignInWritten, Problem> {
    let parsed = Login::parse(login).map_err(|_not_a_login| not_found(login))?;
    match db
        .put_account_sign_in(&parsed, wanted, own_id, preconditions, ctx)
        .map_err(|error| Problem::database(&error))?
    {
        SignInWrite::Written {
            change,
            previous,
            current,
            removed,
            ended_sessions,
            revoked,
            waiting_tokens,
            continuing_tokens,
            factor_left_to_provider,
        } => {
            let value = |account| serde_json::to_value(spec(account)).unwrap_or(Value::Null);
            Ok(AccountSignInWritten {
                result: change.into(),
                dry_run: ctx.dry_run,
                diff: diff(
                    AccountSignIn::FIELDS,
                    Some(&value(&previous)),
                    Some(&value(&current)),
                ),
                removed: removed.into(),
                ended_sessions: count(ended_sessions),
                waiting_tokens: count(waiting_tokens),
                continuing_tokens: count(continuing_tokens),
                affected_tokens: cascaded(&revoked)?,
                second_factor_left_to_provider: factor_left_to_provider,
                resource: document(&current, ctx.now)?,
            })
        }
        SignInWrite::NotFound => Err(not_found(login)),
        SignInWrite::ServiceAccount => Err(Problem::with_detail(
            ProblemKind::NotFound,
            format!("{login:?} is a service account: nobody logs in to it"),
        )),
        SignInWrite::PreconditionFailed => Err(precondition_failed()),
        SignInWrite::LastAdmin => Err(Problem::with_detail(
            ProblemKind::LastAdmin,
            format!(
                "besides {login:?} there is no active admin with a password, and one has to stay for the day the provider is gone; make another person an admin first"
            ),
        )
        .refused_by(LAST_ADMIN)),
        SignInWrite::OwnAccount => Err(Problem::with_detail(
            ProblemKind::OwnAccount,
            "nobody changes how they log in to their own account this way; another admin does, or the operator with `stuffcloud-app user sign-in`",
        )
        .refused_by(OWN_ACCOUNT)),
        SignInWrite::NotLinked => Err(Problem::with_detail(
            ProblemKind::NoLinkedProvider,
            format!(
                "{login:?} is not linked with the sign-in provider of the settings, so nobody could log in to it any more; the person links it first, at /account/provider"
            ),
        )),
    }
}

/// `GET /api/v1/admin/users/{login}/sign-in`.
#[utoipa::path(
    get,
    path = "/api/v1/admin/users/{login}/sign-in",
    tag = "admin",
    operation_id = "getUserSignIn",
    params(("login" = String, Path, description = "The person's login name")),
    responses(
        (status = 200, description = "Whether the person logs in through the sign-in provider only", body = AccountSignInDocument,
            headers(("ETag" = String, description = "Strong entity tag, for If-Match"))),
        (status = 401, description = "Not authenticated", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "The account or token lacks the permission admin:users:read", body = ProblemBody, content_type = "application/problem+json"),
        (status = 404, description = "No person has this login name", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn get_user_sign_in(
    State(state): State<AppState>,
    Path(login): Path<String>,
) -> Response {
    let now = state.now_millis();
    match run(&state, move |db| read(db, &login, now)).await {
        Ok(document) => {
            let etag = document.meta.etag.clone();
            with_etag(StatusCode::OK, document, &etag)
        }
        Err(problem) => problem.into_response(),
    }
}

async fn put_inner(
    state: &AppState,
    login: String,
    request: Request<Body>,
) -> Result<Response, Problem> {
    let (parts, body) = request.into_parts();
    let own_id = caller(&parts)?.id;
    let ctx = write_context(state, &parts)?;
    let preconditions = preconditions(&parts.headers)?;
    require_json(&parts.headers)?;
    let bytes = read_body(&parts, body).await?;
    let wanted: AccountSignIn = parse_document(&bytes)?;
    let written = write(state, &parts, move |db| {
        put(db, &login, wanted, Some(own_id), &preconditions, &ctx)
    })
    .await?;
    let etag = written.resource.meta.etag.clone();
    Ok(written_response(
        written.result,
        written.dry_run,
        Some(etag),
        written,
    ))
}

/// `PUT /api/v1/admin/users/{login}/sign-in`.
#[utoipa::path(
    put,
    path = "/api/v1/admin/users/{login}/sign-in",
    tag = "admin",
    operation_id = "putUserSignIn",
    params(
        ("login" = String, Path, description = "The person's login name"),
        ("dry_run" = Option<bool>, Query, description = "Validate and report what would be removed and what would end, change nothing"),
        ("If-Match" = Option<String>, Header, description = "Write only if the current ETag matches"),
        ("X-CSRF-Token" = Option<String>, Header, description = "The CSRF token from GET /api/v1/auth/session (required for browser sessions)"),
    ),
    request_body(content = AccountSignIn, description = "The full writable shape; a `meta` member is ignored"),
    responses(
        (status = 200, description = "Updated or unchanged (or a dry run). provider_only: true removes the password, the passkeys, the authenticator app, the recovery codes and the reset link of the account for good, refuses to set any of them up again, and ends its sessions; its API tokens go on for as long after its last login through the provider as the settings group provider-only says. provider_only: false gives nothing back: the person logs in through the provider still, and a reset link gives the account a password", body = AccountSignInWritten),
        (status = 400, description = "Malformed body, header or query", body = ProblemBody, content_type = "application/problem+json"),
        (status = 401, description = "Not authenticated", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "The account lacks the permission admin:users:write, the session needs a step-up (step-up-required), the caller is an API token, or the Origin or CSRF check failed", body = ProblemBody, content_type = "application/problem+json"),
        (status = 404, description = "No person has this login name (nothing is created)", body = ProblemBody, content_type = "application/problem+json"),
        (status = 409, description = "The account is an admin and no other active admin has a password (last-admin), it is the caller's own account (own-account), or it is not linked with the provider of the settings (no-linked-provider)", body = ProblemBody, content_type = "application/problem+json"),
        (status = 412, description = "If-Match failed", body = ProblemBody, content_type = "application/problem+json"),
        (status = 413, description = "Body too large", body = ProblemBody, content_type = "application/problem+json"),
        (status = 415, description = "Body is not JSON", body = ProblemBody, content_type = "application/problem+json"),
        (status = 422, description = "Invalid fields", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn put_user_sign_in(
    State(state): State<AppState>,
    Path(login): Path<String>,
    request: Request<Body>,
) -> Response {
    put_inner(&state, login, request)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}
