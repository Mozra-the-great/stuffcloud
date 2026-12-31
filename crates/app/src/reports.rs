//! What moderators do about reported sites (H-11, #55, ADR 0082 and 0084): `/api/v1/admin/reports`, and what `stuffcloud-app report ...` shares
//! with it. The blocks themselves are in [`crate::site_blocks`].
//!
//! - Reading needs `moderation:read`, everything else `moderation:write`. Moderators have both without being an admin.
//! - **A moderator sees of the owner the login name and nothing else**, and of the site its address, its state and whether there is a password.
//! - **What somebody wrote is a text of a stranger.** It is a string in JSON here, and whoever shows it shows it as plain text. It is in no log
//!   line and not in the audit log.
//! - "Take down" blocks the site: its owner cannot put it online again, as after `POST /api/v1/admin/sites/{id}/take-down`. Its content goes on
//!   the blocklist unless the request says no ([`crate::blocklist`]).
//! - **A ban needs a step-up**, like every other way to disable an account, so no API token can do it; and a moderator bans ordinary users only.
//! - A case has an entity tag. Whoever only closes it should send it, so that a report that came in meanwhile is not closed unread. Whoever takes the
//!   site down should not: somebody who reports it again and again would hold that up.

use axum::body::Body;
use axum::extract::{Path, State};
use axum::http::{Request, StatusCode};
use axum::response::{IntoResponse, Response};
use serde::Serialize;
use stuffcloud_core::hosting::Visibility;
use stuffcloud_core::moderation::{BanOwnerRequest, CaseQuery, HandleReportRequest};
use stuffcloud_core::session::Role;
use stuffcloud_core::site_report::Reason;
use stuffcloud_core::site_state::SiteState;
use stuffcloud_db::{
    Appeal, BanStep, CaseStep, Database, Handling, KeptReport, PersonWrite, Preconditions,
    REPORT_KIND, ReportCase, Site, WriteContext, block_etag,
};
use utoipa::ToSchema;

use crate::access::{BAN_ABOVE, LAST_ADMIN, OWN_ACCOUNT};
use crate::accounts::parse_body;
use crate::admin_accounts::AdminAccountEnded;
use crate::problem::{Problem, ProblemBody, ProblemKind};
use crate::report_files::Intake;
use crate::resource::{WriteChange, not_found, precondition_failed, preconditions, rfc3339};
use crate::sites::failed;
use crate::state::AppState;
use crate::token_api::{caller, run, with_etag, write, write_context};

/// The queue below `/api/v1`.
pub const REPORTS_PATH: &str = "/admin/reports";
/// One case below `/api/v1`.
pub const REPORT_PATH: &str = "/admin/reports/{id}";
/// Says what came of it; below `/api/v1`.
pub const HANDLE_REPORT_PATH: &str = "/admin/reports/{id}/handle";
/// Disables the account of the owner; below `/api/v1`.
pub const BAN_OWNER_PATH: &str = "/admin/reports/{id}/ban-owner";

/// A site as a moderator sees it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct ReportedSite {
    /// Its id.
    #[schema(example = 7)]
    pub id: i64,
    /// Where it is.
    #[schema(example = "garden.example.org")]
    pub address: String,
    /// The login name of the owner; absent for a site of nobody.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(example = "alice")]
    pub owner: Option<String>,
    /// Who gets it.
    pub visibility: Visibility,
    /// Whether visitors have to give a password.
    pub has_password: bool,
    /// Its state without the block.
    pub state: SiteState,
    /// Since when it is blocked (RFC 3339, UTC); absent: it is not.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub blocked_since: Option<String>,
    /// When its owner sent an appeal against the block; absent: not yet.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub appealed_at: Option<String>,
    /// The entity tag of its block, for `If-Match` when that is changed or ended; absent: it is not blocked.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub block_etag: Option<String>,
}

impl ReportedSite {
    pub(crate) fn new(site: &Site, owner: Option<String>) -> Result<Self, Problem> {
        Ok(Self {
            id: site.id,
            address: site.address.clone(),
            owner,
            visibility: site.visibility,
            has_password: site.password.is_some(),
            state: site.state,
            blocked_since: site
                .blocked
                .as_ref()
                .map(|blocked| rfc3339(blocked.at))
                .transpose()?,
            appealed_at: site.appeal().map(|appeal| rfc3339(appeal.at)).transpose()?,
            block_etag: block_etag(site).map(|tag| format!("\"{tag}\"")),
        })
    }
}

/// What came of a case.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct HandlingDocument {
    /// When (RFC 3339, UTC). Who it was says the audit log.
    pub handled_at: String,
    /// Whether the site was taken down.
    pub taken_down: bool,
    /// What the moderator noted.
    pub note: String,
}

impl HandlingDocument {
    fn new(handling: Handling) -> Result<Self, Problem> {
        Ok(Self {
            handled_at: rfc3339(handling.at)?,
            taken_down: handling.taken_down,
            note: handling.note,
        })
    }
}

/// What the owner of a blocked site says against the block. The words of a stranger: show them as text only.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct AppealDocument {
    /// When it was sent (RFC 3339, UTC).
    pub sent_at: String,
    /// The text.
    pub text: String,
}

impl AppealDocument {
    pub(crate) fn of(site: &Site) -> Result<Option<Self>, Problem> {
        let document = |appeal: &Appeal| {
            Ok(Self {
                sent_at: rfc3339(appeal.at)?,
                text: appeal.text.clone(),
            })
        };
        site.appeal().map(document).transpose()
    }
}

/// The ban of the owner because of a case.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct BanDocument {
    /// When (RFC 3339, UTC). An admin may have enabled the account again since.
    pub banned_at: String,
    /// Why.
    pub reason: String,
}

/// One report. It proves nothing about who sent it, and a script of the site itself can send some.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct ReportDocument {
    /// What is wrong, as somebody chose it.
    pub reason: Reason,
    /// What somebody wrote about it, or nothing. Plain text of a stranger: never markup, and links in it can lead anywhere.
    pub note: String,
    /// When (RFC 3339, UTC).
    pub reported_at: String,
}

impl ReportDocument {
    fn new(report: KeptReport) -> Result<Self, Problem> {
        Ok(Self {
            reason: report.reason,
            note: report.note,
            reported_at: rfc3339(report.reported_at)?,
        })
    }
}

/// How often a reason was given.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct ReasonCount {
    /// The reason.
    pub reason: Reason,
    /// How many reports had it, those included that were only counted.
    pub count: u64,
}

/// Everything that was reported about one site until a moderator dealt with it, without the reports themselves.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct ReportCaseSummary {
    /// Never used again.
    #[schema(example = 12)]
    pub id: i64,
    /// The address of the site when it was reported first.
    #[schema(example = "garden.example.org")]
    pub address: String,
    /// How many reports there were.
    pub count: u64,
    /// The reasons that were given, each once.
    pub reasons: Vec<ReasonCount>,
    /// When the first one came (RFC 3339, UTC).
    pub first_reported_at: String,
    /// When the last one came.
    pub last_reported_at: String,
    /// The site as it is now; absent: it is deleted, or its row cannot be read.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub site: Option<ReportedSite>,
    /// What came of it; absent: it waits for a moderator.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub handling: Option<HandlingDocument>,
    /// The account of the owner was disabled because of it; absent: it was not.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ban: Option<BanDocument>,
    /// What the owner says against the block of the site as it is now; absent: nothing, or the site is not blocked.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub appeal: Option<AppealDocument>,
    /// The entity tag. It changes with every report that is kept.
    pub etag: String,
}

/// A case with its reports.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct ReportCaseDocument {
    /// The case.
    #[serde(flatten)]
    pub case: ReportCaseSummary,
    /// The first reports, and at least one of each reason; the oldest first.
    pub reports: Vec<ReportDocument>,
    /// How many others there were; only their number is kept.
    pub not_kept: u64,
}

impl ReportCaseDocument {
    fn new(case: ReportCase) -> Result<Self, Problem> {
        let etag = format!("\"{}\"", case.etag());
        let not_kept = case.reports.iter().map(|report| report.not_kept).sum();
        let reasons: Vec<ReasonCount> = Reason::ALL
            .into_iter()
            .map(|reason| ReasonCount {
                reason,
                count: case
                    .reports
                    .iter()
                    .filter(|report| report.reason == reason)
                    .map(|report| report.not_kept.saturating_add(1))
                    .sum(),
            })
            .filter(|one| one.count > 0)
            .collect();
        let appeal = case
            .site
            .as_ref()
            .map(|(site, _owner)| AppealDocument::of(site))
            .transpose()?
            .flatten();
        Ok(Self {
            case: ReportCaseSummary {
                id: case.id,
                count: reasons.iter().map(|one| one.count).sum(),
                reasons,
                first_reported_at: rfc3339(case.opened_at)?,
                last_reported_at: rfc3339(case.last_at)?,
                site: case
                    .site
                    .map(|(site, owner)| ReportedSite::new(&site, owner))
                    .transpose()?,
                handling: case.handling.map(HandlingDocument::new).transpose()?,
                ban: case
                    .ban
                    .map(|(at, reason)| {
                        Ok::<_, Problem>(BanDocument {
                            banned_at: rfc3339(at)?,
                            reason,
                        })
                    })
                    .transpose()?,
                appeal,
                etag,
                address: case.address,
            },
            reports: case
                .reports
                .into_iter()
                .map(ReportDocument::new)
                .collect::<Result<_, _>>()?,
            not_kept,
        })
    }
}

/// `GET /api/v1/admin/reports`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct ReportList {
    /// Whether reports arrive at all.
    pub intake: Intake,
    /// The cases: open ones, the oldest first, or handled ones, the newest first.
    pub cases: Vec<ReportCaseSummary>,
    /// The `after` of the next page; absent on the last one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next: Option<i64>,
}

/// The answer to [`HandleReportRequest`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct ReportHandled {
    /// Whether this was a dry run (then nothing was changed).
    pub dry_run: bool,
    /// The case as it is now (or would be).
    pub case: ReportCaseDocument,
}

/// The answer to [`BanOwnerRequest`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct OwnerBanned {
    /// Whether this was a dry run (then nothing was changed).
    pub dry_run: bool,
    /// `updated`: the account is disabled now (or would be). `unchanged`: it was before.
    pub result: WriteChange,
    /// What ended with it.
    pub ended: AdminAccountEnded,
    /// How many of its sites went offline.
    pub sites_offline: u64,
    /// The case as it is now (or would be).
    pub case: ReportCaseDocument,
}

/// A page of the queue.
///
/// # Errors
///
/// 500.
pub(crate) fn list(
    db: &Database,
    query: &CaseQuery,
    intake: Intake,
) -> Result<ReportList, Problem> {
    let page = db.cases_page(query).map_err(failed)?;
    Ok(ReportList {
        intake,
        cases: page
            .cases
            .into_iter()
            .map(|case| Ok(ReportCaseDocument::new(case)?.case))
            .collect::<Result<_, Problem>>()?,
        next: page.next,
    })
}

/// The id of a case in a path or an argument; whatever is none belongs to no case.
pub(crate) fn case_id(text: &str) -> Result<i64, Problem> {
    text.parse()
        .map_err(|_no_number| not_found(REPORT_KIND, text))
}

/// One case.
///
/// # Errors
///
/// 404, 500.
pub(crate) fn read(db: &Database, id: i64) -> Result<ReportCaseDocument, Problem> {
    let case = db.report_case(id).map_err(failed)?;
    ReportCaseDocument::new(case.ok_or_else(|| not_found(REPORT_KIND, &id.to_string()))?)
}

/// Notes what came of a case, and takes its site down if that is wanted.
///
/// # Errors
///
/// 404, 409, 412, 500.
pub(crate) fn handle(
    db: &Database,
    id: i64,
    request: &HandleReportRequest,
    preconditions: &Preconditions,
    ctx: &WriteContext,
) -> Result<ReportHandled, Problem> {
    let conflict = |detail: &str| Problem::with_detail(ProblemKind::Conflict, detail);
    match db
        .handle_case(id, preconditions, request, ctx)
        .map_err(failed)?
    {
        CaseStep::Done(case) => Ok(ReportHandled {
            dry_run: ctx.dry_run,
            case: ReportCaseDocument::new(*case)?,
        }),
        CaseStep::NotFound => Err(not_found(REPORT_KIND, &id.to_string())),
        CaseStep::PreconditionFailed => Err(precondition_failed()),
        CaseStep::AlreadyHandled => Err(conflict("somebody has dealt with these reports already")),
    }
}

/// Disables the account of the owner of a reported site. `by`: the role and the account of whoever asks; the operator is an admin without one.
///
/// # Errors
///
/// 403, 404, 409, 412, 500.
pub(crate) fn ban(
    db: &Database,
    id: i64,
    by: (Role, Option<i64>),
    request: &BanOwnerRequest,
    preconditions: &Preconditions,
    ctx: &WriteContext,
) -> Result<OwnerBanned, Problem> {
    let (case, written) = match db
        .ban_owner(id, by, &request.reason, preconditions, ctx)
        .map_err(failed)?
    {
        BanStep::Done(case, written) => (case, *written),
        BanStep::NotFound => return Err(not_found(REPORT_KIND, &id.to_string())),
        BanStep::PreconditionFailed => return Err(precondition_failed()),
        BanStep::NoOwner => {
            return Err(Problem::with_detail(
                ProblemKind::Conflict,
                "the site belongs to no account",
            ));
        }
        BanStep::NotAllowed(role) => {
            return Err(Problem::with_detail(
                ProblemKind::Forbidden,
                format!(
                    "a moderator bans ordinary users only, and this account has the role {}; an admin can disable it",
                    role.as_str()
                ),
            )
            .refused_by(BAN_ABOVE));
        }
        BanStep::Refused(why) => return Err(not_disabled(&why)),
    };
    let PersonWrite::Written {
        change,
        ended,
        sites,
        ..
    } = written
    else {
        return Err(not_disabled(&written));
    };
    Ok(OwnerBanned {
        dry_run: ctx.dry_run,
        result: change.into(),
        ended: ended.into(),
        sites_offline: sites.offline,
        case: ReportCaseDocument::new(*case)?,
    })
}

/// Why the account behind a site cannot be disabled.
fn not_disabled(why: &PersonWrite) -> Problem {
    match why {
        PersonWrite::LastAdmin => Problem::with_detail(
            ProblemKind::LastAdmin,
            "the site belongs to the only active admin with a password",
        )
        .refused_by(LAST_ADMIN),
        PersonWrite::OwnAccount => Problem::with_detail(
            ProblemKind::OwnAccount,
            "this is a site of your own account, and nobody disables their own",
        )
        .refused_by(OWN_ACCOUNT),
        _ => Problem::with_detail(
            ProblemKind::Conflict,
            "the site belongs to a service account, which cannot be disabled: an admin can revoke its tokens or delete it",
        ),
    }
}

pub(crate) fn bad_query(error: impl std::fmt::Display) -> Problem {
    Problem::with_detail(ProblemKind::BadRequest, error.to_string())
}

pub(crate) fn json<T: Serialize>(result: Result<T, Problem>) -> Response {
    match result {
        Ok(document) => axum::Json(document).into_response(),
        Err(problem) => problem.into_response(),
    }
}

/// `GET /api/v1/admin/reports`.
#[utoipa::path(
    get,
    path = "/api/v1/admin/reports",
    tag = "moderation",
    operation_id = "listReports",
    params(
        ("state" = Option<String>, Query, description = "`open` (default): the reports that wait for a moderator, the oldest first. `handled`: the others, the newest first"),
        ("limit" = Option<u16>, Query, description = "Cases on the page, 1 to 200 (default 50)"),
        ("after" = Option<i64>, Query, description = "Continue after this case (`next` of the page before)"),
    ),
    responses(
        (status = 200, description = "A page of the reported sites", body = ReportList),
        (status = 400, description = "Invalid query (an unknown or repeated parameter, a value that is not allowed)", body = ProblemBody, content_type = "application/problem+json"),
        (status = 401, description = "Not authenticated", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "The account or token lacks the permission moderation:read", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn list_reports(State(state): State<AppState>, request: Request<Body>) -> Response {
    let query = match CaseQuery::parse(request.uri().query()) {
        Ok(query) => query,
        Err(error) => return bad_query(error).into_response(),
    };
    let files = std::sync::Arc::clone(state.report_files());
    json(run(&state, move |db| list(db, &query, files.intake())).await)
}

/// `GET /api/v1/admin/reports/{id}`.
#[utoipa::path(
    get,
    path = "/api/v1/admin/reports/{id}",
    tag = "moderation",
    operation_id = "getReport",
    params(("id" = String, Path, description = "The id of the case")),
    responses(
        (status = 200, description = "The case with its reports", body = ReportCaseDocument, headers(("ETag" = String, description = "Entity tag of the case"))),
        (status = 401, description = "Not authenticated", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "The account or token lacks the permission moderation:read", body = ProblemBody, content_type = "application/problem+json"),
        (status = 404, description = "No such case", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn get_report(State(state): State<AppState>, Path(id): Path<String>) -> Response {
    match run(&state, move |db| read(db, case_id(&id)?)).await {
        Ok(case) => {
            let etag = case.case.etag.clone();
            with_etag(StatusCode::OK, case, &etag)
        }
        Err(problem) => problem.into_response(),
    }
}

async fn handle_inner(
    state: &AppState,
    id: &str,
    request: Request<Body>,
) -> Result<Response, Problem> {
    let (parts, body) = request.into_parts();
    let ctx = write_context(state, &parts)?;
    let preconditions = preconditions(&parts.headers)?;
    let id = case_id(id)?;
    let form: HandleReportRequest = parse_body(&parts, body).await?;
    let handled = write(state, &parts, move |db| {
        handle(db, id, &form, &preconditions, &ctx)
    })
    .await?;
    if !handled.dry_run {
        // The files of the site have to be read, or go.
        state.hosting().wake();
    }
    let etag = handled.case.case.etag.clone();
    Ok(with_etag(StatusCode::OK, handled, &etag))
}

/// `POST /api/v1/admin/reports/{id}/handle`.
#[utoipa::path(
    post,
    path = "/api/v1/admin/reports/{id}/handle",
    tag = "moderation",
    operation_id = "handleReport",
    params(
        ("id" = String, Path, description = "The id of the case"),
        ("dry_run" = Option<bool>, Query, description = "Check only, change nothing"),
        ("If-Match" = Option<String>, Header, description = "Write only if the current ETag matches: no report came in since the case was read. Leave it out to take a site down, or reports that keep coming hold that up"),
        ("If-None-Match" = Option<String>, Header, description = "Write only if the current ETag does not match"),
        ("X-CSRF-Token" = Option<String>, Header, description = "The CSRF token from GET /api/v1/auth/session (required for browser sessions)"),
    ),
    request_body = HandleReportRequest,
    responses(
        (status = 200, description = "The case is closed (or a dry run). With `take_down` its site is blocked: it is offline until a moderator ends that, whatever its owner does. Its content goes on the blocklist a moment later unless `block_content` is false. A site that is deleted already is not in the answer; its name stays held for nobody, and without `take_down` it goes back to its owner. A report after this opens a new case", body = ReportHandled, headers(("ETag" = String, description = "Entity tag of the case"))),
        (status = 400, description = "Malformed header, query or body", body = ProblemBody, content_type = "application/problem+json"),
        (status = 401, description = "Not authenticated", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "The account or token lacks the permission moderation:write, or the Origin or CSRF check failed", body = ProblemBody, content_type = "application/problem+json"),
        (status = 404, description = "No such case", body = ProblemBody, content_type = "application/problem+json"),
        (status = 409, description = "Somebody has dealt with it already (conflict)", body = ProblemBody, content_type = "application/problem+json"),
        (status = 412, description = "If-Match / If-None-Match failed", body = ProblemBody, content_type = "application/problem+json"),
        (status = 413, description = "The body is too large", body = ProblemBody, content_type = "application/problem+json"),
        (status = 415, description = "The body is no JSON", body = ProblemBody, content_type = "application/problem+json"),
        (status = 422, description = "Invalid fields", body = ProblemBody, content_type = "application/problem+json"),
        (status = 503, description = "The case is closed and the site is blocked, but the web server may still serve it (still-served)", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn handle_report(
    State(state): State<AppState>,
    Path(id): Path<String>,
    request: Request<Body>,
) -> Response {
    handle_inner(&state, &id, request)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}

async fn ban_inner(
    state: &AppState,
    id: &str,
    request: Request<Body>,
) -> Result<Response, Problem> {
    let (parts, body) = request.into_parts();
    let user = caller(&parts)?;
    let ctx = write_context(state, &parts)?;
    let preconditions = preconditions(&parts.headers)?;
    let id = case_id(id)?;
    let form: BanOwnerRequest = parse_body(&parts, body).await?;
    let banned = write(state, &parts, move |db| {
        ban(
            db,
            id,
            (user.role, Some(user.id)),
            &form,
            &preconditions,
            &ctx,
        )
    })
    .await?;
    let etag = banned.case.case.etag.clone();
    Ok(with_etag(StatusCode::OK, banned, &etag))
}

/// `POST /api/v1/admin/reports/{id}/ban-owner`.
#[utoipa::path(
    post,
    path = "/api/v1/admin/reports/{id}/ban-owner",
    tag = "moderation",
    operation_id = "banReportedOwner",
    params(
        ("id" = String, Path, description = "The id of the case, open or handled"),
        ("dry_run" = Option<bool>, Query, description = "Report what would end, change nothing"),
        ("If-Match" = Option<String>, Header, description = "Write only if the current ETag matches"),
        ("If-None-Match" = Option<String>, Header, description = "Write only if the current ETag does not match"),
        ("X-CSRF-Token" = String, Header, description = "The CSRF token from GET /api/v1/auth/session"),
    ),
    request_body = BanOwnerRequest,
    responses(
        (status = 200, description = "The account of the owner is disabled (or a dry run): its sessions and API tokens ended, and its sites are offline until an admin enables it again (`PUT /api/v1/admin/users/{login}`). The case stays open or handled as it was", body = OwnerBanned, headers(("ETag" = String, description = "Entity tag of the case"))),
        (status = 400, description = "Malformed header, query or body", body = ProblemBody, content_type = "application/problem+json"),
        (status = 401, description = "Not authenticated", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "The account lacks the permission moderation:write, the session needs a step-up (step-up-required), the caller is an API token or a moderator who asks for a moderator or an admin, or the Origin or CSRF check failed", body = ProblemBody, content_type = "application/problem+json"),
        (status = 404, description = "No such case", body = ProblemBody, content_type = "application/problem+json"),
        (status = 409, description = "The site belongs to nobody or to a service account (conflict), to the caller (own-account) or to the last usable admin (last-admin)", body = ProblemBody, content_type = "application/problem+json"),
        (status = 412, description = "If-Match / If-None-Match failed", body = ProblemBody, content_type = "application/problem+json"),
        (status = 413, description = "The body is too large", body = ProblemBody, content_type = "application/problem+json"),
        (status = 415, description = "The body is no JSON", body = ProblemBody, content_type = "application/problem+json"),
        (status = 422, description = "Invalid fields", body = ProblemBody, content_type = "application/problem+json"),
        (status = 503, description = "The account is disabled, but the web server may still serve its sites (still-served)", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn ban_reported_owner(
    State(state): State<AppState>,
    Path(id): Path<String>,
    request: Request<Body>,
) -> Response {
    ban_inner(&state, &id, request)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_account_that_stays_says_why() {
        for (why, kind) in [
            (PersonWrite::LastAdmin, ProblemKind::LastAdmin),
            (PersonWrite::OwnAccount, ProblemKind::OwnAccount),
            (PersonWrite::ServiceAccount, ProblemKind::Conflict),
        ] {
            assert_eq!(not_disabled(&why).kind(), kind);
        }
    }
}
