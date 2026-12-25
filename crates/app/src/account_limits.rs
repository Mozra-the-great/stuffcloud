//! The limits of one account (SPEC 8.4, SF53, ADR 0053 and 0061): what an admin sets for a person or a service account
//! instead of the settings group `quotas`, and what applies to an account and is used.
//!
//! - `GET` / `PUT /api/v1/admin/users/{login}/limits` (`admin:users:read|write`), as
//!   `stuffcloud-app limits get|put <login>` on the host. Like `/admin/users/{login}/tokens` it is there for service
//!   accounts too. Every account has the resource, so there is nothing to create or to delete: a field that is `null`
//!   follows the instance.
//! - `GET /api/v1/account/limits` (`account:read`): what applies to the own account.

use axum::Json;
use axum::body::Body;
use axum::extract::{Path, State};
use axum::http::{Request, StatusCode};
use axum::response::{IntoResponse, Response};
use serde::Serialize;
use stuffcloud_core::account::Login;
use stuffcloud_core::account_limits::AccountLimits;
use stuffcloud_core::body::Writable;
use stuffcloud_db::{Database, LimitsOfAccount, LimitsWrite, Preconditions, WriteContext};
use utoipa::ToSchema;

use crate::problem::{Problem, ProblemBody, ProblemKind};
use crate::resource::{
    FieldChange, WriteChange, diff, parse_document, preconditions, read_body, require_json, rfc3339,
};
use crate::state::AppState;
use crate::token_api::{caller, run, with_etag, write, write_context, written_response};
use crate::tokens::precondition_failed;

/// The limits of one account below `/api/v1`.
pub const USER_LIMITS_PATH: &str = "/admin/users/{login}/limits";
/// The limits of the caller's account below `/api/v1`.
pub const OWN_LIMITS_PATH: &str = "/account/limits";

/// What an account may have: its own limits, and those of the settings group `quotas` for the rest.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
pub struct LimitsInEffect {
    /// Names of sites: the sites, and the names that are held for the account after it deleted one, below the site base
    /// of a zone.
    #[schema(example = 100)]
    pub sites: u32,
    /// The bytes that all its sites can take together, with the versions that are not published yet. Each file and each
    /// directory counts 4096 bytes on top of its content.
    #[schema(example = 5_000_000_000_u64)]
    pub storage_bytes: u64,
    /// The bytes of one version of a site.
    #[schema(example = 200_000_000)]
    pub site_bytes: u64,
    /// The files of one version of a site.
    #[schema(example = 5000)]
    pub site_files: u32,
    /// The directories of one version of a site.
    #[schema(example = 5000)]
    pub site_folders: u32,
}

/// What an account uses of its limits. The numbers of one site are with the site.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
pub struct LimitsUsed {
    /// Names of sites, as the limit counts them.
    #[schema(example = 3)]
    pub sites: u32,
    /// Bytes, as the limit counts them. A file that is being sent counts with the size it announced.
    #[schema(example = 1_250_000)]
    pub storage_bytes: u64,
}

/// The read-only part of the limits of an account.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct AccountLimitsMeta {
    /// The strong entity tag, exactly as in the `ETag` header (with quotes). It changes with the limits of the
    /// account, not with what is used or with the settings of the instance.
    pub etag: String,
    /// The login name.
    pub login: String,
    /// When the limits of the account were changed last (RFC 3339, UTC); absent while it has none of its own.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub updated_at: Option<String>,
    /// What applies to the account now.
    pub in_effect: LimitsInEffect,
    /// What it uses of that. It can be more, when the limit became lower: then nothing new is possible.
    pub used: LimitsUsed,
}

/// The limits of an account as an admin reads them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct AccountLimitsDocument {
    /// The writable fields.
    #[serde(flatten)]
    pub body: AccountLimits,
    /// Read-only facts; ignored when the document is sent back with `PUT`.
    pub meta: AccountLimitsMeta,
}

/// The answer to a write of the limits of an account.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
pub struct AccountLimitsWritten {
    /// What happened: `updated` or `unchanged`.
    pub result: WriteChange,
    /// Whether this was a dry run (then nothing was changed).
    pub dry_run: bool,
    /// Every field that changed (or would change).
    pub diff: Vec<FieldChange>,
    /// The limits after the write.
    pub resource: AccountLimitsDocument,
}

/// The limits of the own account.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
pub struct OwnLimits {
    /// What applies to the account now.
    pub in_effect: LimitsInEffect,
    /// What it uses of that.
    pub used: LimitsUsed,
}

fn own(limits: &LimitsOfAccount) -> OwnLimits {
    OwnLimits {
        in_effect: LimitsInEffect {
            sites: limits.in_effect.sites_per_account,
            storage_bytes: limits.in_effect.storage_bytes(),
            site_bytes: limits.in_effect.site_bytes(),
            site_files: limits.in_effect.site_files,
            site_folders: limits.in_effect.site_folders,
        },
        used: LimitsUsed {
            sites: limits.sites_used,
            storage_bytes: limits.usage.storage(),
        },
    }
}

pub(crate) fn document(limits: &LimitsOfAccount) -> Result<AccountLimitsDocument, Problem> {
    let OwnLimits { in_effect, used } = own(limits);
    Ok(AccountLimitsDocument {
        body: limits.own.clone(),
        meta: AccountLimitsMeta {
            etag: format!("\"{}\"", limits.etag()),
            login: limits.login.clone(),
            updated_at: limits.updated_at.map(rfc3339).transpose()?,
            in_effect,
            used,
        },
    })
}

fn not_found(login: &str) -> Problem {
    Problem::with_detail(
        ProblemKind::NotFound,
        format!("no account has the login name {login:?}"),
    )
}

fn find(db: &Database, login: &str, now: i64) -> Result<LimitsOfAccount, Problem> {
    let parsed = Login::parse(login).map_err(|_not_a_login| not_found(login))?;
    db.account_limits(&parsed, now)
        .map_err(|error| Problem::database(&error))?
        .ok_or_else(|| not_found(login))
}

/// The limits of a person or a service account.
///
/// # Errors
///
/// 404, 500.
pub(crate) fn read(db: &Database, login: &str, now: i64) -> Result<AccountLimitsDocument, Problem> {
    document(&find(db, login, now)?)
}

/// Sets them. Nothing that the account has is taken away.
///
/// # Errors
///
/// 404, 412, 500.
pub(crate) fn put(
    db: &Database,
    login: &str,
    limits: &AccountLimits,
    preconditions: &Preconditions,
    ctx: &WriteContext,
) -> Result<AccountLimitsWritten, Problem> {
    let parsed = Login::parse(login).map_err(|_not_a_login| not_found(login))?;
    match db
        .put_account_limits(&parsed, limits, preconditions, ctx)
        .map_err(|error| Problem::database(&error))?
    {
        LimitsWrite::Written {
            change,
            previous,
            current,
        } => {
            let value = |limits: &LimitsOfAccount| serde_json::to_value(&limits.own).ok();
            Ok(AccountLimitsWritten {
                result: change.into(),
                dry_run: ctx.dry_run,
                diff: diff(
                    AccountLimits::FIELDS,
                    value(&previous).as_ref(),
                    value(&current).as_ref(),
                ),
                resource: document(&current)?,
            })
        }
        LimitsWrite::NotFound => Err(not_found(login)),
        LimitsWrite::PreconditionFailed => Err(precondition_failed()),
    }
}

/// `GET /api/v1/admin/users/{login}/limits`.
#[utoipa::path(
    get,
    path = "/api/v1/admin/users/{login}/limits",
    tag = "admin",
    operation_id = "getUserLimits",
    params(("login" = String, Path, description = "The login name of a person or a service account")),
    responses(
        (status = 200, description = "The limits of the account, what applies to it and what it uses", body = AccountLimitsDocument,
            headers(("ETag" = String, description = "Strong entity tag, for If-Match"))),
        (status = 401, description = "Not authenticated", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "The account or token lacks the permission admin:users:read", body = ProblemBody, content_type = "application/problem+json"),
        (status = 404, description = "No account has this login name", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn get_user_limits(State(state): State<AppState>, Path(login): Path<String>) -> Response {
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
    let ctx = write_context(state, &parts)?;
    let preconditions = preconditions(&parts.headers)?;
    require_json(&parts.headers)?;
    let bytes = read_body(body, state.limits().max_body_bytes).await?;
    let limits: AccountLimits = parse_document(&bytes)?;
    let written = write(state, &parts, move |db| {
        put(db, &login, &limits, &preconditions, &ctx)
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

/// `PUT /api/v1/admin/users/{login}/limits`.
#[utoipa::path(
    put,
    path = "/api/v1/admin/users/{login}/limits",
    tag = "admin",
    operation_id = "putUserLimits",
    params(
        ("login" = String, Path, description = "The login name of a person or a service account"),
        ("dry_run" = Option<bool>, Query, description = "Validate and report the diff, change nothing"),
        ("If-Match" = Option<String>, Header, description = "Write only if the current ETag matches"),
        ("X-CSRF-Token" = Option<String>, Header, description = "The CSRF token from GET /api/v1/auth/session (required for browser sessions)"),
    ),
    request_body(content = AccountLimits, description = "The full writable shape (null: as the settings group quotas says); a `meta` member is ignored"),
    responses(
        (status = 200, description = "Updated or unchanged (or a dry run). A limit below what the account has takes nothing away; it only refuses new sites and files, and the publish of a version that is too large now", body = AccountLimitsWritten),
        (status = 400, description = "Malformed body, header or query", body = ProblemBody, content_type = "application/problem+json"),
        (status = 401, description = "Not authenticated", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "The account or token lacks the permission admin:users:write, or the Origin or CSRF check failed", body = ProblemBody, content_type = "application/problem+json"),
        (status = 404, description = "No account has this login name (nothing is created)", body = ProblemBody, content_type = "application/problem+json"),
        (status = 412, description = "If-Match failed", body = ProblemBody, content_type = "application/problem+json"),
        (status = 413, description = "Body too large", body = ProblemBody, content_type = "application/problem+json"),
        (status = 415, description = "Body is not JSON", body = ProblemBody, content_type = "application/problem+json"),
        (status = 422, description = "Invalid fields", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn put_user_limits(
    State(state): State<AppState>,
    Path(login): Path<String>,
    request: Request<Body>,
) -> Response {
    put_inner(&state, login, request)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}

async fn own_inner(state: &AppState, request: Request<Body>) -> Result<Response, Problem> {
    let (parts, _body) = request.into_parts();
    let login = caller(&parts)?.login;
    let now = state.now_millis();
    let limits = run(state, move |db| find(db, &login, now)).await?;
    Ok(Json(own(&limits)).into_response())
}

/// `GET /api/v1/account/limits`.
#[utoipa::path(
    get,
    path = "/api/v1/account/limits",
    tag = "account",
    operation_id = "getOwnLimits",
    responses(
        (status = 200, description = "What applies to the own account and what it uses", body = OwnLimits),
        (status = 401, description = "Not authenticated", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "The token lacks the scope account:read", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn get_own_limits(State(state): State<AppState>, request: Request<Body>) -> Response {
    own_inner(&state, request)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}
