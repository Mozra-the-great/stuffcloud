//! The accounts of persons as an admin manages them (A-09, ADR 0033, SPEC 6): the list with its
//! filters, one account, its role and its state. The routes and `stuffcloud-app user` share the
//! functions here; the rules that hold in every order of writes live in
//! `stuffcloud_db::admin_accounts`.
//!
//! - `GET /api/v1/admin/users` and `GET /api/v1/admin/users/{login}` need `admin:users:read`.
//! - `PUT /api/v1/admin/users/{login}` is `Requirement::StepUp(admin:users:write)`: whoever may make
//!   an admin may do everything, for good, so an API token never may, and a session only right
//!   after it confirmed its password (ADR 0026). It changes an account and never creates one.
//! - `POST /api/v1/admin/users/{login}/second-factor/release` needs the same: it opens an account again that was locked because it
//!   has no second factor (ADR 0080).
//!
//! Only persons are here. A service account has a resource of its own ([`crate::token_api`]).

use axum::Json;
use axum::body::Body;
use axum::extract::{Path, State};
use axum::http::{Request, StatusCode};
use axum::response::{IntoResponse, Response};
use serde::Serialize;
use serde_json::Value;
use stuffcloud_core::account::Login;
use stuffcloud_core::admin_account::{AccountQuery, AdminAccountSpec};
use stuffcloud_core::body::Writable;
use stuffcloud_db::{
    AccountDetails, Database, Ended, FactorRelease, PersonWrite, Preconditions, WriteContext,
};
use utoipa::ToSchema;

use crate::access::{LAST_ADMIN, OWN_ACCOUNT};
use crate::account_sign_in::access_until;
use crate::hosting_loss::{SitesLosingDocument, SitesReturningDocument};
use crate::problem::{Problem, ProblemBody, ProblemKind};
use crate::resource::{
    FieldChange, WriteChange, diff, parse_document, preconditions, read_body, require_json, rfc3339,
};
use crate::state::AppState;
use crate::token_api::{caller, run, with_etag, write, write_context, written_response};
use crate::tokens::{TokenDocument, cascaded, precondition_failed};

/// The accounts of persons below `/api/v1`.
pub const USERS_PATH: &str = "/admin/users";
/// One person's account below `/api/v1`.
pub const USER_PATH: &str = "/admin/users/{login}";
/// More time for the second factor of a person, below `/api/v1`.
pub const USER_FACTOR_RELEASE_PATH: &str = "/admin/users/{login}/second-factor/release";

/// The read-only part of an account document. It holds no password, hash or secret, only whether
/// there is one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct AdminAccountMeta {
    /// Internal id: what the audit log names the account by.
    pub id: i64,
    /// The strong entity tag, exactly as in the `ETag` header (with quotes).
    pub etag: String,
    /// The login name (the key of the resource).
    pub login: String,
    /// The e-mail address; absent when the account has none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub email: Option<String>,
    /// Creation time (RFC 3339, UTC).
    pub created_at: String,
    /// When the account changed last (RFC 3339, UTC).
    pub updated_at: String,
    /// When it was disabled (RFC 3339, UTC); absent while it is active.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub disabled_at: Option<String>,
    /// Whether the account has a password.
    pub has_password: bool,
    /// Whether the account has a second factor: an active authenticator app or a passkey.
    pub second_factor: bool,
    /// When it last stopped being an admin (RFC 3339, UTC). While this is there, reset links for the
    /// account come only from the host, as for an admin (#388). Absent: it never was one, is one
    /// now, or the operator allowed reset links again.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub admin_until: Option<String>,
    /// Until when the account has time to set up the second factor that the instance asks of it (RFC 3339, UTC; ADR 0080). Absent when
    /// it lacks none. A time that has passed: it is over.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub second_factor_until: Option<String>,
    /// Whether the account is locked because that time is over, until somebody releases it
    /// (`POST .../second-factor/release`). An admin whose time is over is not while no other admin could release them.
    pub second_factor_overdue: bool,
    /// Since when the account logs in through the sign-in provider only (`PUT .../sign-in`, ADR 0081; RFC 3339, UTC). Absent when it does
    /// not have to.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub provider_only_since: Option<String>,
    /// Only then: until when its sessions and API tokens work without another login there (RFC 3339, UTC). A time that has passed:
    /// they do not. Absent when it has not logged in there yet.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub provider_access_until: Option<String>,
}

/// A person's account as `GET` returns it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct AdminAccountDocument {
    /// The writable fields.
    #[serde(flatten)]
    pub body: AdminAccountSpec,
    /// Read-only facts; ignored when the document is sent back with `PUT`.
    pub meta: AdminAccountMeta,
}

/// A page of accounts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct AdminAccountList {
    /// The accounts, by login name.
    pub users: Vec<AdminAccountDocument>,
    /// The value of `after` for the next page; absent on the last one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next: Option<String>,
}

/// What a write ended (or would end).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct AdminAccountEnded {
    /// Browser sessions of the account.
    pub sessions: u64,
    /// API tokens: those of the account and what they made, also for other accounts.
    pub tokens: u64,
    /// Pending invitations the account or one of those tokens made.
    pub invitations: u64,
    /// Password reset links that still worked: those for the account and those it made for others.
    pub reset_links: u64,
}

impl From<Ended> for AdminAccountEnded {
    fn from(ended: Ended) -> Self {
        let count = |number: usize| u64::try_from(number).unwrap_or(u64::MAX);
        Self {
            sessions: count(ended.sessions),
            tokens: count(ended.tokens),
            invitations: count(ended.invitations),
            reset_links: count(ended.reset_links),
        }
    }
}

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde calls it with a reference"
)]
const fn is_zero(number: &u64) -> bool {
    *number == 0
}

/// The answer to a write of an account.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
pub struct AdminAccountWritten {
    /// What happened: `updated` or `unchanged`.
    pub result: WriteChange,
    /// Whether this was a dry run (then nothing was changed).
    pub dry_run: bool,
    /// Every field that changed (or would change).
    pub diff: Vec<FieldChange>,
    /// What ended with the change (or would end). Service accounts are not part of it, see
    /// `service_accounts_to_check`.
    pub ended: AdminAccountEnded,
    /// The API tokens counted in `ended`, with their owners and scopes; never a secret. Absent when
    /// there are none.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub affected_tokens: Vec<TokenDocument>,
    /// How many sites of the account go offline at once: it is disabled, or it may not host them any more and their days without that
    /// right were used up before. They are not changed and come back as they were. Absent when there are none.
    #[serde(skip_serializing_if = "is_zero")]
    pub sites_offline: u64,
    /// How many sites of the account are served again, because it is enabled or may host them again. Absent when there are none.
    #[serde(skip_serializing_if = "is_zero")]
    pub sites_online: u64,
    /// The published sites whose owners may not host them any more after this change (or would not, in a dry run). They stay online
    /// until the times given here. Absent when there are none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hosting_lost: Option<SitesLosingDocument>,
    /// The published sites whose owners may host them again: they stay online, or come back. Absent when there are none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hosting_returned: Option<SitesReturningDocument>,
    /// When an admin is demoted or disabled: the login names of the service accounts with more than
    /// the role `user`, or with a live token that has a scope beyond the role (it works again when the
    /// role is raised). They and their tokens stay, also when this admin made them, so check them if
    /// the account may have leaked. Absent when there are none, and for every other change.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub service_accounts_to_check: Vec<String>,
    /// The account after the write.
    pub resource: AdminAccountDocument,
}

/// The answer to a release.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct FactorReleased {
    /// `updated`: the account has the whole time again; `unchanged`: nothing of it was used up.
    pub result: WriteChange,
    /// Whether this was a dry run (then nothing was changed).
    pub dry_run: bool,
    /// How many sessions ended (or would, in a dry run): those that an account had from before it was locked.
    pub ended_sessions: u64,
    /// The account after it.
    pub resource: AdminAccountDocument,
}

/// The document of an account at `now`.
fn document(account: &AccountDetails, now: i64) -> Result<AdminAccountDocument, Problem> {
    Ok(AdminAccountDocument {
        body: account.spec(),
        meta: AdminAccountMeta {
            id: account.user.id,
            etag: format!("\"{}\"", account.etag()),
            login: account.user.login.clone(),
            email: account.email.clone(),
            created_at: rfc3339(account.user.created_at)?,
            updated_at: rfc3339(account.updated_at)?,
            disabled_at: account.disabled_at.map(rfc3339).transpose()?,
            has_password: account.has_password,
            second_factor: account.second_factor,
            admin_until: account.admin_until.map(rfc3339).transpose()?,
            second_factor_until: account
                .factor_deadline
                .map(|deadline| rfc3339(deadline.until(now)))
                .transpose()?,
            second_factor_overdue: account
                .factor_deadline
                .is_some_and(|deadline| deadline.locked),
            provider_only_since: account
                .provider_access
                .map(|access| rfc3339(access.since))
                .transpose()?,
            provider_access_until: access_until(account.provider_access, now)?,
        },
    })
}

fn value(account: &AccountDetails) -> Value {
    serde_json::to_value(account.spec()).unwrap_or(Value::Null)
}

fn not_found(login: &str) -> Problem {
    Problem::with_detail(
        ProblemKind::NotFound,
        format!("no person has the login name {login:?}"),
    )
}

/// A page of the accounts that match `query`, as they are at `now`.
///
/// # Errors
///
/// 500 when the database fails.
pub fn list(db: &Database, query: &AccountQuery, now: i64) -> Result<AdminAccountList, Problem> {
    let page = db
        .persons(query)
        .map_err(|error| Problem::database(&error))?;
    Ok(AdminAccountList {
        users: page
            .accounts
            .iter()
            .map(|account| document(account, now))
            .collect::<Result<_, _>>()?,
        next: page.next,
    })
}

/// One account, as it is at `now`.
///
/// # Errors
///
/// 404 (also for a service account), 500.
pub fn read(db: &Database, login: &str, now: i64) -> Result<AdminAccountDocument, Problem> {
    let parsed = Login::parse(login).map_err(|_not_a_login| not_found(login))?;
    let account = db
        .person(&parsed)
        .map_err(|error| Problem::database(&error))?
        .ok_or_else(|| not_found(login))?;
    document(&account, now)
}

/// Sets the role and the state of an account. `own_id` is the account that sends the write (`None`
/// for the operator's command line).
///
/// # Errors
///
/// 404 (also for a service account), 409 (the last usable admin, the caller's own account; both are
/// marked for the audit log), 412, 500.
pub fn put(
    db: &Database,
    login: &str,
    spec: AdminAccountSpec,
    own_id: Option<i64>,
    preconditions: &Preconditions,
    ctx: &WriteContext,
) -> Result<AdminAccountWritten, Problem> {
    let parsed = Login::parse(login).map_err(|_not_a_login| not_found(login))?;
    match db
        .put_person(&parsed, spec, own_id, preconditions, ctx)
        .map_err(|error| Problem::database(&error))?
    {
        PersonWrite::Written {
            change,
            previous,
            current,
            ended,
            revoked,
            sites,
            hosting,
            service_accounts_to_check,
        } => Ok(AdminAccountWritten {
            result: change.into(),
            dry_run: ctx.dry_run,
            diff: diff(
                AdminAccountSpec::FIELDS,
                Some(&value(&previous)),
                Some(&value(&current)),
            ),
            ended: ended.into(),
            affected_tokens: cascaded(&revoked)?,
            sites_offline: sites.offline,
            sites_online: sites.online,
            hosting_lost: SitesLosingDocument::new(&hosting)?,
            hosting_returned: SitesReturningDocument::new(&hosting),
            service_accounts_to_check,
            resource: document(&current, ctx.now)?,
        }),
        PersonWrite::NotFound => Err(not_found(login)),
        PersonWrite::ServiceAccount => Err(Problem::with_detail(
            ProblemKind::NotFound,
            format!(
                "{login:?} is a service account: it has a role but no state, and is managed as a service account"
            ),
        )),
        PersonWrite::PreconditionFailed => Err(precondition_failed()),
        PersonWrite::LastAdmin => Err(Problem::with_detail(
            ProblemKind::LastAdmin,
            format!(
                "{login:?} is the only active admin with a password; make another person an admin first"
            ),
        )
        .refused_by(LAST_ADMIN)),
        PersonWrite::OwnAccount => Err(Problem::with_detail(
            ProblemKind::OwnAccount,
            "nobody changes the role or the state of their own account; another admin does, or the operator with `stuffcloud-app user put`",
        )
        .refused_by(OWN_ACCOUNT)),
    }
}

/// Lets reset links of an admin and by mail reach an account again that was an admin (#388). Only for
/// the operator's command line; there is no route on purpose.
///
/// # Errors
///
/// 404 (also for a service account), 500.
pub fn allow_reset_links(
    db: &Database,
    login: &str,
    ctx: &WriteContext,
) -> Result<AdminAccountDocument, Problem> {
    let parsed = Login::parse(login).map_err(|_not_a_login| not_found(login))?;
    let (_change, account) = db
        .allow_reset_links(&parsed, ctx)
        .map_err(|error| Problem::database(&error))?
        .ok_or_else(|| not_found(login))?;
    document(&account, ctx.now)
}

/// Gives the person `login` the whole time to set up a second factor again, whether it is locked or not (ADR 0080). `own_id` is the
/// account that asks (`None` for the operator's command line).
///
/// # Errors
///
/// 404 (also for a service account), 409 for the own account, 500.
pub fn release_factor(
    db: &Database,
    login: &str,
    own_id: Option<i64>,
    ctx: &WriteContext,
) -> Result<FactorReleased, Problem> {
    let parsed = Login::parse(login).map_err(|_not_a_login| not_found(login))?;
    match db
        .release_factor_time(&parsed, own_id, ctx)
        .map_err(|error| Problem::database(&error))?
    {
        FactorRelease::Released {
            change,
            ended_sessions,
            account,
        } => Ok(FactorReleased {
            result: change.into(),
            dry_run: ctx.dry_run,
            ended_sessions: u64::try_from(ended_sessions).unwrap_or(u64::MAX),
            resource: document(&account, ctx.now)?,
        }),
        FactorRelease::NotFound => Err(not_found(login)),
        FactorRelease::ServiceAccount => Err(Problem::with_detail(
            ProblemKind::NotFound,
            format!("{login:?} is a service account: nobody asks a second factor of it"),
        )),
        FactorRelease::OwnAccount => Err(Problem::with_detail(
            ProblemKind::OwnAccount,
            "nobody gives their own account more time for a second factor; another admin does, or the operator with `stuffcloud-app user release`",
        )
        .refused_by(OWN_ACCOUNT)),
    }
}

/// `GET /api/v1/admin/users`.
#[utoipa::path(
    get,
    path = "/api/v1/admin/users",
    tag = "admin",
    operation_id = "listUsers",
    params(
        ("search" = Option<String>, Query, description = "Only accounts whose login name or e-mail address contains this text (at most 254 bytes, case does not matter, no pattern characters)"),
        ("role" = Option<String>, Query, description = "Only accounts with this role: `user`, `moderator` or `admin`"),
        ("state" = Option<String>, Query, description = "Only accounts in this state: `active` or `disabled`"),
        ("limit" = Option<u16>, Query, description = "Accounts on the page, 1 to 200 (default 50)"),
        ("after" = Option<String>, Query, description = "Continue after this login name (`next` of the page before)"),
    ),
    responses(
        (status = 200, description = "A page of the persons' accounts, by login name; service accounts are not among them", body = AdminAccountList),
        (status = 400, description = "Invalid query (an unknown or repeated parameter, a value that is not allowed)", body = ProblemBody, content_type = "application/problem+json"),
        (status = 401, description = "Not authenticated", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "The account or token lacks the permission admin:users:read", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn list_users(State(state): State<AppState>, request: Request<Body>) -> Response {
    let query = match AccountQuery::parse(request.uri().query()) {
        Ok(query) => query,
        Err(error) => {
            return Problem::with_detail(ProblemKind::BadRequest, error.to_string())
                .into_response();
        }
    };
    let now = state.now_millis();
    match run(&state, move |db| list(db, &query, now)).await {
        Ok(page) => Json(page).into_response(),
        Err(problem) => problem.into_response(),
    }
}

/// `GET /api/v1/admin/users/{login}`.
#[utoipa::path(
    get,
    path = "/api/v1/admin/users/{login}",
    tag = "admin",
    operation_id = "getUser",
    params(("login" = String, Path, description = "The person's login name")),
    responses(
        (status = 200, description = "The account", body = AdminAccountDocument,
            headers(("ETag" = String, description = "Strong entity tag, for If-Match"))),
        (status = 401, description = "Not authenticated", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "The account or token lacks the permission admin:users:read", body = ProblemBody, content_type = "application/problem+json"),
        (status = 404, description = "No person has this login name", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn get_user(State(state): State<AppState>, Path(login): Path<String>) -> Response {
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
    let spec: AdminAccountSpec = parse_document(&bytes)?;
    let written: AdminAccountWritten = write(state, &parts, move |db| {
        put(db, &login, spec, Some(own_id), &preconditions, &ctx)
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

/// `PUT /api/v1/admin/users/{login}`.
#[utoipa::path(
    put,
    path = "/api/v1/admin/users/{login}",
    tag = "admin",
    operation_id = "putUser",
    params(
        ("login" = String, Path, description = "The person's login name"),
        ("dry_run" = Option<bool>, Query, description = "Validate and report the diff and what would end, change nothing"),
        ("If-Match" = Option<String>, Header, description = "Write only if the current ETag matches"),
        ("X-CSRF-Token" = Option<String>, Header, description = "The CSRF token from GET /api/v1/auth/session (required for browser sessions)"),
    ),
    request_body(content = AdminAccountSpec, description = "The full writable shape; a `meta` member is ignored"),
    responses(
        (status = 200, description = "Updated or unchanged (or a dry run). A new role ends the sessions of the account; disabling ends its sessions, API tokens, sign-in challenges, reset links and invitations, and takes its sites offline until it is enabled again. Service accounts stay: service_accounts_to_check names those with a higher role or a token beyond their role when an admin loses the role or is disabled", body = AdminAccountWritten),
        (status = 400, description = "Malformed body, header or query", body = ProblemBody, content_type = "application/problem+json"),
        (status = 401, description = "Not authenticated", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "The account lacks the permission admin:users:write, the session needs a step-up (step-up-required), the caller is an API token, or the Origin or CSRF check failed", body = ProblemBody, content_type = "application/problem+json"),
        (status = 404, description = "No person has this login name (nothing is created)", body = ProblemBody, content_type = "application/problem+json"),
        (status = 409, description = "The change would take the last usable admin (last-admin), or it is the caller's own account (own-account)", body = ProblemBody, content_type = "application/problem+json"),
        (status = 412, description = "If-Match failed", body = ProblemBody, content_type = "application/problem+json"),
        (status = 413, description = "Body too large", body = ProblemBody, content_type = "application/problem+json"),
        (status = 415, description = "Body is not JSON", body = ProblemBody, content_type = "application/problem+json"),
        (status = 422, description = "Invalid fields", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn put_user(
    State(state): State<AppState>,
    Path(login): Path<String>,
    request: Request<Body>,
) -> Response {
    put_inner(&state, login, request)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}

async fn release_inner(
    state: &AppState,
    login: String,
    request: Request<Body>,
) -> Result<Response, Problem> {
    let (parts, _body) = request.into_parts();
    let own_id = caller(&parts)?.id;
    let ctx = write_context(state, &parts)?;
    let released = write(state, &parts, move |db| {
        release_factor(db, &login, Some(own_id), &ctx)
    })
    .await?;
    Ok(Json(released).into_response())
}

/// `POST /api/v1/admin/users/{login}/second-factor/release`.
#[utoipa::path(
    post,
    path = "/api/v1/admin/users/{login}/second-factor/release",
    tag = "admin",
    operation_id = "releaseUserSecondFactor",
    params(
        ("login" = String, Path, description = "The person's login name"),
        ("dry_run" = Option<bool>, Query, description = "Report what would happen, change nothing"),
        ("X-CSRF-Token" = Option<String>, Header, description = "The CSRF token from GET /api/v1/auth/session (required for browser sessions)"),
    ),
    responses(
        (status = 200, description = "The account has the whole time to set up a second factor again (settings group second-factor), and is no longer locked for it; the sessions it had from before end when it was locked. Until it has set one up, whoever knows its password can do that. If somebody else may know it, make a reset link, wait until the new password is set, and release the account then: the old password works until the link is used", body = FactorReleased),
        (status = 400, description = "Malformed or unknown query parameter", body = ProblemBody, content_type = "application/problem+json"),
        (status = 401, description = "Not authenticated", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "The account lacks the permission admin:users:write, the session needs a step-up (step-up-required), the caller is an API token, or the Origin or CSRF check failed", body = ProblemBody, content_type = "application/problem+json"),
        (status = 404, description = "No person has this login name", body = ProblemBody, content_type = "application/problem+json"),
        (status = 409, description = "It is the caller's own account (own-account)", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn release_user_factor(
    State(state): State<AppState>,
    Path(login): Path<String>,
    request: Request<Body>,
) -> Response {
    release_inner(&state, login, request)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}
