//! Administration of local accounts (A-03): invitations for the sign-up mode `invite-only` and
//! password reset links issued by an admin (the reset path without e-mail, SPEC 6).
//!
//! - `POST /api/v1/admin/invitations` (`admin:users:write`): a new invitation, optionally for
//!   one e-mail address, valid for 1 to 720 hours. The answer carries the token once (and a
//!   link with it); the database keeps only its hash.
//! - `GET /api/v1/admin/invitations` (`admin:users:read`): the pending invitations, without
//!   tokens, each with who made it.
//! - `DELETE /api/v1/admin/invitations/{id}` (`admin:users:write`): revokes one.
//! - `POST /api/v1/admin/users/{login}/password-reset` (`admin:users:write` **with step-up**, so
//!   a browser session that confirmed its password or a passkey in the last five minutes: never an API token,
//!   #299): a reset token for the account, valid for 60 minutes and once; an older one of the
//!   account stops working. The admin hands the link over; the account sets its own password
//!   with `POST /api/v1/auth/password-reset`, which also revokes every API token of the account.
//!   A link turns the access of whoever holds it into a lasting interactive session of the
//!   person, so a time-limited token must not be able to ask for one. The operator's command
//!   line does the same without an admin session (`stuffcloud-app reset-link <login>`), for the
//!   case that no admin can log in. A link for an admin account comes only from the command
//!   line: through the API a stolen admin session could otherwise take over every other admin
//!   account (#147).
//!   With an SMTP server (A-10, [`crate::mail_api`]) the account asks for the link itself and gets
//!   it by e-mail; never for an admin account.
//!
//! The operator does the same with invitations on the host (`stuffcloud-app invitation ...`,
//! `crate::cli_invitations`); one of the operator names no maker and ends with nobody's role.
//!
//! Links put the token after `#`, so it never reaches a server log or a `Referer` header; the
//! web pages that read them come with the account UI.

use std::fmt;

use axum::Json;
use axum::body::Body;
use axum::extract::{Path, State};
use axum::http::{Request, StatusCode};
use axum::response::{IntoResponse, Response};
use serde::Serialize;
use stuffcloud_core::account::{Email, InvitationRequest, Login};
use stuffcloud_core::csrf::Origin;
use stuffcloud_core::session::HOUR_MS;
use stuffcloud_core::token::Token;
use stuffcloud_db::{Database, Invitation, InvitationOutcome, ResetIssue, token_hash};
use utoipa::ToSchema;

use crate::accounts::{RESET_TTL_MS, parse_body};
use crate::auth::{Authentication, new_token};
use crate::problem::{Problem, ProblemBody, ProblemKind};
use crate::resource::rfc3339;
use crate::state::AppState;
use crate::token_api::{run, write};

/// Route of the invitations below `/api/v1`.
pub const INVITATIONS_PATH: &str = "/admin/invitations";
/// Route of one invitation below `/api/v1`.
pub const INVITATION_PATH: &str = "/admin/invitations/{id}";
/// Route of an admin-issued reset link below `/api/v1`.
pub const RESET_LINK_PATH: &str = "/admin/users/{login}/password-reset";

/// Why the API issues no reset link for an admin account.
pub const ADMIN_RESET_REFUSED: &str =
    "reset links for admin accounts are issued only on the host: stuffcloud-app reset-link <login>";

/// Why the API refuses a reset link for an account that was an admin (#388).
pub const FORMER_ADMIN_RESET_REFUSED: &str = "this account was an admin, so its reset links are issued only on the host: stuffcloud-app reset-link <login>";

/// The link of an invitation.
#[must_use]
pub fn invitation_link(app: &Origin, token: &Token) -> String {
    format!("{app}/register#invitation={}", token.to_hex())
}

/// The link of a password reset.
#[must_use]
pub fn reset_link(app: &Origin, token: &Token) -> String {
    format!("{app}/password-reset#token={}", token.to_hex())
}

/// A pending invitation (`GET`, never with its token).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct InvitationView {
    /// Id (to revoke it).
    pub id: i64,
    /// The only e-mail address that may use it, if any.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub email: Option<String>,
    /// Creation time (RFC 3339, UTC).
    pub created_at: String,
    /// Expiry (RFC 3339, UTC).
    pub expires_at: String,
    /// The login name of the admin who made it. Absent: the operator did, on the host.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub created_by: Option<String>,
    /// The same with the credential, as the audit log names it: `user:<id>/session` or
    /// `user:<id>/token:<id>`. Absent for the operator, or when that entry is gone.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(example = "user:1/token:7")]
    pub actor: Option<String>,
}

impl InvitationView {
    fn of(invitation: Invitation) -> Result<Self, Problem> {
        Ok(Self {
            id: invitation.id,
            email: invitation.email,
            created_at: rfc3339(invitation.created_at)?,
            expires_at: rfc3339(invitation.expires_at)?,
            created_by: invitation.created_by,
            actor: invitation.actor,
        })
    }
}

/// `GET /api/v1/admin/invitations`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct InvitationList {
    /// The pending invitations, oldest first.
    pub invitations: Vec<InvitationView>,
}

/// `POST /api/v1/admin/invitations`: the only time the token is shown.
#[derive(Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct InvitationCreated {
    /// The invitation.
    #[serde(flatten)]
    pub invitation: InvitationView,
    /// The token for `POST /api/v1/auth/register` (`invitation`).
    pub token: String,
    /// The registration link with the token.
    pub link: String,
}

/// Leaves the token and the link that contains it out.
impl fmt::Debug for InvitationCreated {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("InvitationCreated")
            .field("invitation", &self.invitation)
            .finish_non_exhaustive()
    }
}

/// A password reset link: the only time the token is shown.
#[derive(Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct ResetLink {
    /// The token for `POST /api/v1/auth/password-reset`.
    pub token: String,
    /// The reset link with the token.
    pub link: String,
    /// Expiry (RFC 3339, UTC).
    pub expires_at: String,
}

/// Leaves the token and the link that contains it out.
impl fmt::Debug for ResetLink {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ResetLink")
            .field("expires_at", &self.expires_at)
            .finish_non_exhaustive()
    }
}

/// The admin behind a request and their audit actor (`user:<id>/session` or
/// `user:<id>/token:<id>`, #299); the guard admits only requests with an account.
fn admin_actor(request_parts: &axum::http::request::Parts) -> Result<(i64, String), Problem> {
    let authentication = Authentication::of(request_parts);
    match (authentication.user(), authentication.actor()) {
        (Some(user), Some(actor)) => Ok((user.id, actor)),
        _ => Err(Problem::with_detail(
            ProblemKind::Unauthenticated,
            "this needs a login or an API token",
        )),
    }
}

/// Makes an invitation at `now`. `by` is the admin's internal id and audit actor; `None` for the
/// operator's command line. The form is valid already.
pub(crate) fn invite(
    db: &Database,
    app: &Origin,
    form: &InvitationRequest,
    by: Option<(i64, &str)>,
    now: i64,
) -> Result<InvitationCreated, Problem> {
    let email = form
        .email
        .as_deref()
        .map(Email::parse)
        .transpose()
        .map_err(|error| Problem::internal(&error))?;
    let token = new_token()?;
    let expires_at = now.saturating_add(i64::from(form.hours()).saturating_mul(HOUR_MS));
    let outcome = db
        .create_invitation(&token_hash(&token), email.as_ref(), by, expires_at, now)
        .map_err(|error| Problem::database(&error))?;
    match outcome {
        InvitationOutcome::Created(invitation) => Ok(InvitationCreated {
            invitation: InvitationView::of(invitation)?,
            link: invitation_link(app, &token),
            token: token.to_hex(),
        }),
        InvitationOutcome::TooMany => Err(Problem::with_detail(
            ProblemKind::LimitReached,
            format!(
                "{} invitations are pending; revoke some or let them expire",
                stuffcloud_db::accounts::MAX_PENDING_INVITATIONS
            ),
        )),
    }
}

/// The pending invitations at `now`.
pub(crate) fn pending(db: &Database, now: i64) -> Result<InvitationList, Problem> {
    let invitations = db
        .pending_invitations(now)
        .map_err(|error| Problem::database(&error))?
        .into_iter()
        .map(InvitationView::of)
        .collect::<Result<Vec<_>, _>>()?;
    Ok(InvitationList { invitations })
}

/// Revokes the invitation with this id, as `actor` (`None`: the operator).
pub(crate) fn revoke(
    db: &Database,
    id: &str,
    actor: Option<&str>,
    now: i64,
) -> Result<(), Problem> {
    let revoked = match id.parse() {
        Ok(id) => db
            .revoke_invitation(id, actor, now)
            .map_err(|error| Problem::database(&error))?,
        Err(_not_a_number) => false,
    };
    if revoked {
        Ok(())
    } else {
        Err(Problem::with_detail(
            ProblemKind::NotFound,
            format!("invitation {id:?} does not exist"),
        ))
    }
}

async fn create_inner(state: &AppState, request: Request<Body>) -> Result<Response, Problem> {
    let (parts, body) = request.into_parts();
    let (admin, actor) = admin_actor(&parts)?;
    let form: InvitationRequest = parse_body(&parts, body).await?;
    let app = state.auth().app_origin.clone();
    let now = state.now_millis();
    let created: InvitationCreated = write(state, &parts, move |db| {
        invite(db, &app, &form, Some((admin, &actor)), now)
    })
    .await?;
    Ok((StatusCode::CREATED, Json(created)).into_response())
}

/// `POST /api/v1/admin/invitations`.
#[utoipa::path(
    post,
    path = "/api/v1/admin/invitations",
    tag = "admin",
    operation_id = "createInvitation",
    params(
        ("X-CSRF-Token" = Option<String>, Header, description = "The CSRF token from GET /api/v1/auth/session (required for browser sessions)"),
    ),
    request_body(content = InvitationRequest, description = "Optionally the e-mail address it is for and its lifetime"),
    responses(
        (status = 201, description = "Created; the token is shown only now", body = InvitationCreated),
        (status = 400, description = "Malformed body", body = ProblemBody, content_type = "application/problem+json"),
        (status = 401, description = "Not authenticated", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "The account or token lacks the permission admin:users:write, or the Origin or CSRF check failed", body = ProblemBody, content_type = "application/problem+json"),
        (status = 409, description = "Too many invitations are pending", body = ProblemBody, content_type = "application/problem+json"),
        (status = 413, description = "Body too large", body = ProblemBody, content_type = "application/problem+json"),
        (status = 415, description = "Body is not JSON", body = ProblemBody, content_type = "application/problem+json"),
        (status = 422, description = "Invalid fields", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn create_invitation(State(state): State<AppState>, request: Request<Body>) -> Response {
    create_inner(&state, request)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}

async fn list_inner(state: &AppState) -> Result<Response, Problem> {
    let now = state.now_millis();
    let list: InvitationList = run(state, move |db| pending(db, now)).await?;
    Ok(Json(list).into_response())
}

/// `GET /api/v1/admin/invitations`.
#[utoipa::path(
    get,
    path = "/api/v1/admin/invitations",
    tag = "admin",
    operation_id = "listInvitations",
    responses(
        (status = 200, description = "The pending invitations (without tokens)", body = InvitationList),
        (status = 401, description = "Not authenticated", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "The account or token lacks the permission admin:users:read", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn list_invitations(State(state): State<AppState>) -> Response {
    list_inner(&state)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}

async fn revoke_inner(
    state: &AppState,
    id: &str,
    request: Request<Body>,
) -> Result<Response, Problem> {
    let (parts, _body) = request.into_parts();
    let (_admin, actor) = admin_actor(&parts)?;
    let id = id.to_owned();
    let now = state.now_millis();
    write(state, &parts, move |db| revoke(db, &id, Some(&actor), now)).await?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

/// `DELETE /api/v1/admin/invitations/{id}`.
#[utoipa::path(
    delete,
    path = "/api/v1/admin/invitations/{id}",
    tag = "admin",
    operation_id = "revokeInvitation",
    params(
        ("id" = String, Path, description = "The id of the invitation"),
        ("X-CSRF-Token" = Option<String>, Header, description = "The CSRF token from GET /api/v1/auth/session (required for browser sessions)"),
    ),
    responses(
        (status = 204, description = "Revoked"),
        (status = 401, description = "Not authenticated", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "The account or token lacks the permission admin:users:write, or the Origin or CSRF check failed", body = ProblemBody, content_type = "application/problem+json"),
        (status = 404, description = "No pending invitation has this id", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn revoke_invitation(
    State(state): State<AppState>,
    Path(id): Path<String>,
    request: Request<Body>,
) -> Response {
    revoke_inner(&state, &id, request)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}

/// What issuing a reset link did.
#[derive(Debug)]
pub enum Issued {
    /// The link (with its token) and its expiry.
    Link(ResetLink),
    /// No account has this login name.
    UnknownUser,
    /// A service account has no password.
    ServiceAccount,
    /// An admin account: only the operator's command line issues its links.
    AdminAccount,
    /// The account was an admin: the same, until the operator allows it again.
    FormerAdmin,
    /// The account is disabled.
    Disabled,
}

/// Why no reset link could be issued ([`issue_reset_link`]).
#[derive(Debug)]
pub enum LinkError {
    /// The database refused or failed.
    Database(stuffcloud_db::DbError),
    /// The random source failed, or the expiry cannot be written.
    Other(String),
}

impl fmt::Display for LinkError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Database(error) => error.fmt(f),
            Self::Other(text) => f.write_str(text),
        }
    }
}

/// Issues a password reset link for `login` (`requested_by`: the admin who asked for it and the
/// audit actor of the request, [`Authentication::actor`] (#317); `None` for the operator's
/// command line). Shared by the API and `stuffcloud-app reset-link`.
///
/// # Errors
///
/// [`LinkError`] when the random source or the database fails.
pub fn issue_reset_link(
    db: &Database,
    app: &Origin,
    login: &Login,
    requested_by: Option<(i64, &str)>,
    now: i64,
) -> Result<Issued, LinkError> {
    let mut bytes = [0_u8; stuffcloud_core::token::TOKEN_BYTES];
    getrandom::fill(&mut bytes).map_err(|error| LinkError::Other(error.to_string()))?;
    let token = Token::from_bytes(bytes);
    let expires_at = now.saturating_add(RESET_TTL_MS);
    let issued = db
        .issue_password_reset(login, &token_hash(&token), requested_by, expires_at, now)
        .map_err(LinkError::Database)?;
    Ok(match issued {
        ResetIssue::Issued(_user) => Issued::Link(ResetLink {
            link: reset_link(app, &token),
            token: token.to_hex(),
            expires_at: rfc3339(expires_at)
                .map_err(|_bad| LinkError::Other("the expiry is out of range".to_owned()))?,
        }),
        ResetIssue::UnknownUser => Issued::UnknownUser,
        ResetIssue::ServiceAccount => Issued::ServiceAccount,
        ResetIssue::AdminAccount => Issued::AdminAccount,
        ResetIssue::FormerAdmin => Issued::FormerAdmin,
        ResetIssue::Disabled => Issued::Disabled,
    })
}

async fn reset_inner(
    state: &AppState,
    login: &str,
    request: Request<Body>,
) -> Result<Response, Problem> {
    let (parts, _body) = request.into_parts();
    let (admin, actor) = admin_actor(&parts)?;
    let missing = || {
        Problem::with_detail(
            ProblemKind::NotFound,
            format!("no account is named {login:?}"),
        )
    };
    let login = Login::parse(login).map_err(|_invalid| missing())?;
    let app = state.auth().app_origin.clone();
    let now = state.now_millis();
    let issued = state
        .db_as(
            &Authentication::of(&parts),
            move |db| match issue_reset_link(db, &app, &login, Some((admin, actor.as_str())), now) {
                Ok(issued) => Ok(Ok(issued)),
                Err(LinkError::Database(error)) => Err(error),
                Err(other) => Ok(Err(other)),
            },
        )
        .await?
        .map_err(|error| Problem::internal(&error))?;
    match issued {
        Issued::Link(link) => Ok((StatusCode::CREATED, Json(link)).into_response()),
        Issued::UnknownUser => Err(missing()),
        Issued::ServiceAccount => Err(Problem::with_detail(
            ProblemKind::Forbidden,
            "service accounts have no password; use an API token",
        )),
        Issued::AdminAccount => Err(Problem::with_detail(
            ProblemKind::Forbidden,
            ADMIN_RESET_REFUSED,
        )),
        Issued::FormerAdmin => Err(Problem::with_detail(
            ProblemKind::Forbidden,
            FORMER_ADMIN_RESET_REFUSED,
        )),
        Issued::Disabled => Err(Problem::with_detail(
            ProblemKind::Conflict,
            "the account is disabled; enable it first",
        )),
    }
}

/// `POST /api/v1/admin/users/{login}/password-reset`.
#[utoipa::path(
    post,
    path = "/api/v1/admin/users/{login}/password-reset",
    tag = "admin",
    operation_id = "createPasswordResetLink",
    params(
        ("login" = String, Path, description = "The login name of the account"),
        ("X-CSRF-Token" = Option<String>, Header, description = "The CSRF token from GET /api/v1/auth/session (required for browser sessions)"),
    ),
    responses(
        (status = 201, description = "The reset link; the token is shown only now and works once within 60 minutes", body = ResetLink),
        (status = 401, description = "Not authenticated", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "The account lacks the permission admin:users:write, the request is an API token's (only a browser session may ask), the session needs a fresh step-up (step-up-required), the account is a service account, or it is or was an admin (its links come only from `stuffcloud-app reset-link`; `detail` says which), or the Origin or CSRF check failed", body = ProblemBody, content_type = "application/problem+json"),
        (status = 404, description = "No account has this login name", body = ProblemBody, content_type = "application/problem+json"),
        (status = 409, description = "The account logs in through the sign-in provider only (provider-only)", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn create_reset_link(
    State(state): State<AppState>,
    Path(login): Path<String>,
    request: Request<Body>,
) -> Response {
    reset_inner(&state, &login, request)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_debug_output_of_a_link_shows_no_token() {
        let app = Origin::parse(b"https://app.example.com").unwrap();
        let token = Token::from_bytes([7; 32]);
        let created = InvitationCreated {
            invitation: InvitationView {
                id: 3,
                email: None,
                created_at: "2025-11-19T00:00:00Z".to_owned(),
                expires_at: "2025-11-20T00:00:00Z".to_owned(),
                created_by: Some("root".to_owned()),
                actor: None,
            },
            token: token.to_hex(),
            link: invitation_link(&app, &token),
        };
        assert_eq!(
            format!("{created:?}"),
            "InvitationCreated { invitation: InvitationView { id: 3, email: None, created_at: \"2025-11-19T00:00:00Z\", expires_at: \"2025-11-20T00:00:00Z\", created_by: Some(\"root\"), actor: None }, .. }"
        );
        let link = ResetLink {
            token: token.to_hex(),
            link: reset_link(&app, &token),
            expires_at: "2025-11-19T01:00:00Z".to_owned(),
        };
        assert_eq!(
            format!("{link:?}"),
            "ResetLink { expires_at: \"2025-11-19T01:00:00Z\", .. }"
        );
    }

    #[test]
    fn a_link_error_says_what_failed() {
        assert_eq!(
            LinkError::Database(stuffcloud_db::DbError::Poisoned).to_string(),
            "the database connection is unusable after a panic"
        );
        assert_eq!(
            LinkError::Other("no entropy".to_owned()).to_string(),
            "no entropy"
        );
    }

    #[test]
    fn links_carry_the_token_after_the_hash() {
        let app = Origin::parse(b"https://app.example.com").unwrap();
        let token = Token::from_bytes([0xab; 32]);
        let hex = "ab".repeat(32);
        assert_eq!(
            invitation_link(&app, &token),
            format!("https://app.example.com/register#invitation={hex}")
        );
        assert_eq!(
            reset_link(&app, &token),
            format!("https://app.example.com/password-reset#token={hex}")
        );
    }

    /// #317: the audit row of a reset link names the actor of the request (the account and the
    /// credential), not a session the hard-wired way; the command line has none.
    #[test]
    fn the_reset_audit_row_names_the_actor_of_the_request() {
        use stuffcloud_core::session::{Role, UserKind};

        let dir = tempfile::tempdir().unwrap();
        let db = Database::open(&dir.path().join("r.sqlite3")).unwrap();
        let _ = db.migrate().unwrap();
        let admin = db
            .create_user("admin", UserKind::Person, Role::Admin, None, 1)
            .unwrap();
        let _alice = db
            .create_user("alice", UserKind::Person, Role::User, None, 1)
            .unwrap();
        let app = Origin::parse(b"https://app.example.com").unwrap();
        let alice = Login::parse("alice").unwrap();
        let as_token = format!("user:{}/token:9", admin.id);
        for requested_by in [Some((admin.id, as_token.as_str())), None] {
            assert!(matches!(
                issue_reset_link(&db, &app, &alice, requested_by, 1_000).unwrap(),
                Issued::Link(_)
            ));
        }
        let actors: Vec<Option<String>> = db
            .audit_log()
            .unwrap()
            .into_iter()
            .filter(|entry| entry.action == "password.reset_issued")
            .map(|entry| entry.actor)
            .collect();
        assert_eq!(actors, [Some(as_token), None]);
    }

    #[test]
    fn handlers_refuse_a_request_without_an_account() {
        let parts = Request::new(()).into_parts().0;
        assert_eq!(
            admin_actor(&parts).unwrap_err().kind(),
            ProblemKind::Unauthenticated
        );
    }

    #[test]
    fn the_admin_and_the_credential_come_from_the_authentication() {
        use stuffcloud_core::policy::Hold;
        use stuffcloud_core::scope::Scopes;
        use stuffcloud_core::session::{Role, UserKind};
        use stuffcloud_db::{Session, User};

        use crate::auth::ApiCaller;

        let admin = User {
            id: 4,
            login: "admin".to_owned(),
            kind: UserKind::Person,
            role: Role::Admin,
            created_at: 0,
        };
        let mut parts = Request::new(()).into_parts().0;
        let _previous = parts.extensions.insert(Authentication::Session(Session {
            id: 1,
            user: admin.clone(),
            token_hash: [0; 32].into(),
            csrf_hash: [0; 32].into(),
            created_at: 0,
            last_seen_at: 0,
            stepped_up_at: None,
            hold: Hold::None,
        }));
        assert_eq!(
            admin_actor(&parts).unwrap(),
            (4, "user:4/session".to_owned())
        );
        let _previous = parts.extensions.insert(Authentication::Token(ApiCaller {
            owner: admin,
            scopes: Scopes::none(),
            token_id: 9,
            expires_at: None,
            token_hash: [0; 32].into(),
            owner_lacks_factor: false,
            awaits_provider: false,
        }));
        assert_eq!(
            admin_actor(&parts).unwrap(),
            (4, "user:4/token:9".to_owned())
        );
    }
}
