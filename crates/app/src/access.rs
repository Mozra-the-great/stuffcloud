//! Central authorisation of every route (A-07, SPEC 6 and 10.4, ADR 0005 and 0010).
//!
//! The rules live in `stuffcloud_core::policy`: one pure function decides (subject, requirement)
//! and denies by default. This module wires it to the router so that no route can be reached
//! without a decision:
//!
//! - A route is registered only through [`Endpoints`], which takes the route's
//!   [`Requirement`] and what it takes as its body ([`Takes`]) together with its handler and puts a guard in front of the
//!   handler. There is no way to add a route without declaring both. A test fails when `server.rs`
//!   registers a route any other way.
//! - [`verify`] compares the declared routes with the operations of the OpenAPI document and
//!   fails (at startup, in `cli::start`) when one has no declared policy or a
//!   declared route is missing from the document.
//! - The guard (`enforce`) runs after [`crate::auth::authenticate`], so the request already
//!   carries its [`Authentication`]. A refusal is 401 for a client that is not logged in and 403
//!   for one that is; both are counted in `stuffcloud_auth_rejections_total{reason}`, and a
//!   refusal of an authenticated account is written to the audit log (internal ids only, at
//!   most once a minute per account and rule; the row names the API token, if one asked).
//! - [`permissions_markdown`] renders the matrix and the route table; `docs/api/permissions.md`
//!   is that output and a test fails when the file is stale.

use std::collections::BTreeSet;
use std::fmt::{self, Write};

use axum::Router;
use axum::extract::{Request, State};
use axum::handler::Handler;
use axum::http::Method;
use axum::middleware::{Next, from_fn_with_state};
use axum::response::{IntoResponse, Response};
use axum::routing::{MethodFilter, on};
use serde_json::Value;
use stuffcloud_core::policy::{self, Access, Decision, Denial, Hold, Requirement, Subject, grant};
use stuffcloud_core::scope::Permission;
use stuffcloud_core::session::Role;
use stuffcloud_db::auth::{ACCESS_DENIED, USER_KIND, actor, token_actor};
use stuffcloud_db::{
    Database, IDENTITY_KIND, LOGIN_REFUSED_LAST_ADMIN, PASSKEY_COUNTER_REGRESSED, PASSKEY_KIND,
};
use utoipa::openapi::OpenApi as Document;

use crate::auth::{Authentication, note_rejection};
use crate::problem::{Problem, ProblemKind};
use crate::request_body::Takes;
use crate::request_places::{Credential, Sender, Who};
use crate::sampler::Admission;
use crate::state::AppState;

/// Decides whether a subject may do what a route requires. [`MatrixPolicy`] is the production
/// policy; tests of other features may use one that allows everything, which is why the state
/// holds a trait object. Nothing else in the application decides.
pub trait AccessPolicy: Send + Sync + fmt::Debug {
    /// The decision for one request; `hold`: what is left to its account for lack of a second factor (ADR 0077, ADR 0080).
    fn decide(&self, subject: &Subject<'_>, access: Access, hold: Hold) -> Decision;
}

/// The permission matrix of `stuffcloud_core::policy`.
#[derive(Debug, Clone, Copy, Default)]
pub struct MatrixPolicy;

impl AccessPolicy for MatrixPolicy {
    fn decide(&self, subject: &Subject<'_>, access: Access, hold: Hold) -> Decision {
        policy::admit(subject, access, hold)
    }
}

/// What the denial audit keys on: the account, the permission (none for a session route), the rule
/// that refused and, for the counter of a passkey, the internal id of the passkey.
pub type DenialKey = (i64, Option<Permission>, &'static str, Option<i64>);

/// One declared route.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Declared {
    /// The HTTP method.
    pub method: Method,
    /// The path as the OpenAPI document spells it (`/api/v1/...`). The router has `{*name}` for a last part that goes
    /// over several segments, which the document cannot say.
    pub path: String,
    /// What the route needs.
    pub requirement: Requirement,
    /// The heaviest hold of an account that can still use it: one that has to set up a second factor first (ADR 0077), or one
    /// whose time for that is over (ADR 0080).
    pub open_to: Hold,
    /// What it takes as its body.
    pub takes: Takes,
}

/// The routes of the application and their requirements. Build it, add routes with
/// [`Endpoints::get`], [`Endpoints::put`] and [`Endpoints::delete`], then take the router and
/// the declarations with [`Endpoints::into_parts`] (actions use [`Endpoints::post`]).
#[derive(Debug)]
pub struct Endpoints {
    state: Option<AppState>,
    router: Router<AppState>,
    declared: Vec<Declared>,
}

/// What the guard in front of one route needs.
#[derive(Debug, Clone)]
struct Guard {
    state: AppState,
    access: Access,
    takes: Takes,
    /// It tells the operator how the app is.
    probe: bool,
    /// It ends a session, a token or an edit link, so it finds a place when the account has no other.
    revokes: bool,
    /// It is a way in: a login, a registration or a password reset. Whoever comes here is a stranger, whatever cookie the browser sends along. Otherwise
    /// a flood with a stolen session would keep its owner from logging in again.
    way_in: bool,
}

/// Whose places a request takes.
const fn who(authentication: &Authentication) -> Who {
    let (user_id, credential) = match authentication {
        Authentication::Session(session) => (session.user.id, Credential::Session(session.id)),
        Authentication::Token(caller) => (caller.owner.id, Credential::Token(caller.token_id)),
        // Whoever has the edit link of a text or the key of a site has no account (ADR 0069, ADR 0083).
        Authentication::Anonymous | Authentication::EditLink(_) | Authentication::SiteKey(_) => {
            return Who::Stranger;
        }
    };
    Who::Account(Sender {
        user_id,
        credential,
    })
}

impl Endpoints {
    /// No routes yet; every route added gets its guard.
    #[must_use]
    pub fn guarded(state: AppState) -> Self {
        Self {
            state: Some(state),
            router: Router::new(),
            declared: Vec::new(),
        }
    }

    /// No routes yet, and no guards: only for reading the declarations (the permissions
    /// document, the startup check), never for serving.
    #[must_use]
    pub fn unguarded() -> Self {
        Self {
            state: None,
            router: Router::new(),
            declared: Vec::new(),
        }
    }

    /// Adds a `GET` route, which takes no body.
    #[must_use]
    pub fn get<H, T>(self, path: &str, access: impl Into<Access>, handler: H) -> Self
    where
        H: Handler<T, AppState>,
        T: 'static,
    {
        let route = (Method::GET, MethodFilter::GET);
        self.add(route, path, access.into(), Takes::Nothing, handler)
    }

    /// Adds a `PUT` route.
    #[must_use]
    pub fn put<H, T>(self, path: &str, access: impl Into<Access>, takes: Takes, handler: H) -> Self
    where
        H: Handler<T, AppState>,
        T: 'static,
    {
        let route = (Method::PUT, MethodFilter::PUT);
        self.add(route, path, access.into(), takes, handler)
    }

    /// Adds a `POST` route (actions, SPEC 10.2).
    #[must_use]
    pub fn post<H, T>(self, path: &str, access: impl Into<Access>, takes: Takes, handler: H) -> Self
    where
        H: Handler<T, AppState>,
        T: 'static,
    {
        let route = (Method::POST, MethodFilter::POST);
        self.add(route, path, access.into(), takes, handler)
    }

    /// Adds a `DELETE` route, which takes no body.
    #[must_use]
    pub fn delete<H, T>(self, path: &str, access: impl Into<Access>, handler: H) -> Self
    where
        H: Handler<T, AppState>,
        T: 'static,
    {
        let route = (Method::DELETE, MethodFilter::DELETE);
        self.add(route, path, access.into(), Takes::Nothing, handler)
    }

    /// Adds a `DELETE` route with which somebody signs out or withdraws what others use for the own account. It has places that nothing else can take
    /// ([`crate::request_places::KeptPlaces`]), and never waits for the client, because it takes no body.
    #[must_use]
    pub fn revoke<H, T>(self, path: &str, access: impl Into<Access>, handler: H) -> Self
    where
        H: Handler<T, AppState>,
        T: 'static,
    {
        let route = (Method::DELETE, MethodFilter::DELETE);
        self.add_with(route, path, access.into(), (Takes::Nothing, true), handler)
    }

    fn add<H, T>(
        self,
        route: (Method, MethodFilter),
        path: &str,
        access: Access,
        takes: Takes,
        handler: H,
    ) -> Self
    where
        H: Handler<T, AppState>,
        T: 'static,
    {
        self.add_with(route, path, access, (takes, false), handler)
    }

    fn add_with<H, T>(
        mut self,
        (method, filter): (Method, MethodFilter),
        path: &str,
        access: Access,
        (takes, revokes): (Takes, bool),
        handler: H,
    ) -> Self
    where
        H: Handler<T, AppState>,
        T: 'static,
    {
        let route = on(filter, handler);
        let route = match &self.state {
            Some(state) => route.route_layer(from_fn_with_state(
                Guard {
                    state: state.clone(),
                    access,
                    takes,
                    probe: !path.starts_with("/api/"),
                    revokes,
                    way_in: access.requirement == Requirement::Public && method == Method::POST,
                },
                enforce,
            )),
            None => route,
        };
        self.router = self.router.route(path, route);
        self.declared.push(Declared {
            method,
            // The document has no name for a part that goes over several segments.
            path: path.replace("{*", "{"),
            requirement: access.requirement,
            open_to: access.open_to,
            takes,
        });
        self
    }

    /// The router (every route behind its guard) and what was declared.
    pub fn into_parts(self) -> (Router<AppState>, Vec<Declared>) {
        (self.router, self.declared)
    }
}

/// The guard in front of every route: decides, and refuses with a problem document. Whoever passes sends no more than the route takes.
async fn enforce(State(guard): State<Guard>, request: Request, next: Next) -> Response {
    let (decision, refused, who) = {
        let fallback = Authentication::Anonymous;
        let authentication = request
            .extensions()
            .get::<Authentication>()
            .unwrap_or(&fallback);
        (
            guard.state.policy().decide(
                &authentication.subject(guard.state.now_millis()),
                guard.access,
                authentication.hold(),
            ),
            Refused::of(authentication),
            who(authentication),
        )
    };
    match decision {
        Decision::Allow => {
            let who = if guard.probe {
                Who::Probe
            } else if guard.way_in {
                Who::Stranger
            } else {
                who
            };
            let place = match guard.state.requests().begin(who, guard.revokes) {
                Ok(place) => place,
                Err(problem) => return problem.into_response(),
            };
            let request = match guard.takes {
                Takes::Json(_) => place.receive(request),
                Takes::Nothing | Takes::Pieces => request,
            };
            let most = guard.state.limits().max_body_bytes;
            let response = next.run(guard.takes.limit(request, most)).await;
            place.answer(response)
        }
        Decision::Deny(denial) => {
            refuse(
                &guard.state,
                refused,
                guard.access.requirement,
                denial,
                request.method().as_str(),
            )
            .await
        }
    }
}

/// Who was refused, for the audit row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Refused {
    /// The account, which the limit of the rows goes by.
    user_id: i64,
    /// The actor of the row: an API token is named (`user:<id>/token:<token id>`), so that its owner
    /// knows which one to revoke (#383); a session is its account (`user:<id>`).
    actor: String,
    /// Whether an API token sent the request.
    by_token: bool,
}

impl Refused {
    /// The sender of a request; `None` for an anonymous one.
    pub(crate) fn of(authentication: &Authentication) -> Option<Self> {
        let user_id = authentication.user()?.id;
        let actor = match authentication {
            Authentication::Token(caller) => token_actor(user_id, caller.token_id),
            Authentication::Session(_)
            | Authentication::Anonymous
            | Authentication::EditLink(_)
            | Authentication::SiteKey(_) => actor(user_id),
        };
        let by_token = matches!(authentication, Authentication::Token(_));
        Some(Self {
            user_id,
            actor,
            by_token,
        })
    }
}

/// Counts and audits a refusal and answers it.
async fn refuse(
    state: &AppState,
    refused: Option<Refused>,
    requirement: Requirement,
    denial: Denial,
    method: &str,
) -> Response {
    note_rejection(state, denial.code(), method);
    let by_token = refused.as_ref().is_some_and(|refused| refused.by_token);
    if let (false, Some(refused)) = (denial.is_unauthenticated(), refused) {
        audit_denial(state, refused, requirement, denial).await;
    }
    problem_for(denial, requirement, by_token).into_response()
}

/// The audit `kind` and the level text of a refused requirement.
#[must_use]
pub fn audit_subject(requirement: Requirement) -> (&'static str, &'static str) {
    match requirement {
        Requirement::Permit(permission)
        | Requirement::Account(permission)
        | Requirement::StepUp(permission)
        | Requirement::Issue(permission) => (permission.area.as_str(), permission.level.as_str()),
        Requirement::Session => ("session", "use"),
        Requirement::EditLink => ("edit-link", "use"),
        Requirement::SiteKey => ("site-key", "use"),
        Requirement::Public => ("public", "use"),
    }
}

/// Writes the refusal of an authenticated account to the audit log, unless the same account
/// was refused by the same rule for the same permission within the last minute.
async fn audit_denial(
    state: &AppState,
    refused: Refused,
    requirement: Requirement,
    denial: Denial,
) {
    let permission = match requirement {
        Requirement::Permit(permission)
        | Requirement::Account(permission)
        | Requirement::StepUp(permission)
        | Requirement::Issue(permission) => Some(permission),
        Requirement::Session
        | Requirement::EditLink
        | Requirement::SiteKey
        | Requirement::Public => None,
    };
    let key = (refused.user_id, permission, denial.code(), None);
    if !admit_denial(state, key) {
        return;
    }
    let (kind, level) = audit_subject(requirement);
    let row = Row {
        actor: refused.actor,
        action: ACCESS_DENIED,
        kind,
        key: format!("{level}:{}", denial.code()),
    };
    write_admitted(state, key, row).await;
}

/// A security event of a known account, as the audit log takes it.
struct Row {
    actor: String,
    action: &'static str,
    kind: &'static str,
    key: String,
}

/// Writes a row that the limit admitted under `key`, in a job of its own. It waits for the write lock
/// like every write that must not get lost: a skipped row would be a refusal nobody finds later
/// (ADR 0005, #357).
async fn write_admitted(state: &AppState, key: DenialKey, row: Row) {
    let in_job = state.clone();
    let _written = state
        .db(move |db| {
            write_denial(&in_job, db, &key, &row);
            Ok(())
        })
        .await;
}

/// A password or a passkey that a session of the account gave and that was refused (#375, ADR 0039).
/// The session may be a stolen one, so its owner has to find it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Attempt {
    /// A step-up with a wrong password.
    StepUpPassword,
    /// A step-up with a passkey that was refused, or with a ceremony that is not its own.
    StepUpPasskey,
    /// A password change with a wrong current password.
    PasswordChange,
    /// A new passkey that was refused, or one for a ceremony that is not its own.
    NewPasskey,
    /// A new passkey that is registered already, here or for another account.
    ExistingPasskey,
    /// A step-up through the provider that was refused, or that another person answered.
    StepUpProvider,
    /// A link with an account of the provider that was refused.
    LinkProvider,
    /// A link with an account of the provider that belongs to another account here.
    LinkedProvider,
}

impl Attempt {
    /// The audit `kind` and `key`; fixed names, nothing from the request.
    const fn subject(self) -> (&'static str, &'static str) {
        match self {
            Self::StepUpPassword => ("session", "step_up:wrong_password"),
            Self::StepUpPasskey => ("session", "step_up:passkey_failed"),
            Self::PasswordChange => ("session", "password:wrong_password"),
            Self::NewPasskey => (PASSKEY_KIND, "add:passkey_failed"),
            Self::ExistingPasskey => (PASSKEY_KIND, "add:passkey_exists"),
            Self::StepUpProvider => ("session", "step_up:provider_failed"),
            Self::LinkProvider => (IDENTITY_KIND, "link:provider_failed"),
            Self::LinkedProvider => (IDENTITY_KIND, "link:provider_taken"),
        }
    }
}

/// Writes a refused attempt of a session of the account `user_id` to the audit log, with the limit of
/// every other refusal: once a minute per account and kind of attempt. The caller counts it in the
/// metrics.
pub(crate) async fn audit_attempt(state: &AppState, user_id: i64, attempt: Attempt) {
    let (kind, text) = attempt.subject();
    let key = (user_id, None, text, None);
    if admit_denial(state, key) {
        let row = Row {
            actor: actor(user_id),
            action: ACCESS_DENIED,
            kind,
            key: text.to_owned(),
        };
        write_admitted(state, key, row).await;
    }
}

/// Writes to the audit log that the counter of the passkey `passkey_id` of the account went back: once a
/// minute per passkey, like a refusal per account (#375, #414).
pub(crate) async fn audit_counter(state: &AppState, user_id: i64, passkey_id: i64) {
    let key = (user_id, None, PASSKEY_COUNTER_REGRESSED, Some(passkey_id));
    if admit_denial(state, key) {
        let row = Row {
            actor: actor(user_id),
            action: PASSKEY_COUNTER_REGRESSED,
            kind: PASSKEY_KIND,
            key: passkey_id.to_string(),
        };
        write_admitted(state, key, row).await;
    }
}

/// Writes to the audit log that a login through the provider was refused, because the groups would have
/// taken the role from the last usable admin (ADR 0043): once a minute.
pub(crate) async fn audit_refused_last_admin(state: &AppState, user_id: i64) {
    let key = (user_id, None, LOGIN_REFUSED_LAST_ADMIN, None);
    if admit_denial(state, key) {
        let row = Row {
            actor: actor(user_id),
            action: LOGIN_REFUSED_LAST_ADMIN,
            kind: USER_KIND,
            key: user_id.to_string(),
        };
        write_admitted(state, key, row).await;
    }
}

/// Whether the limit admits an audit row for `key`; one that will be missing is noted.
fn admit_denial(state: &AppState, key: DenialKey) -> bool {
    admitted(state, state.denial_audit().ask(key))
}

/// Whether a limit admitted a row. One that will be missing from the audit log, because an earlier one
/// failed or because the table is full of other accounts, is noted ([`note_audit_gap`]).
pub(crate) fn admitted(state: &AppState, admission: Admission) -> bool {
    if admission.is_gap() {
        note_audit_gap(state);
    }
    admission == Admission::Admitted
}

/// Notes that the audit log has a gap: the row of a refusal or of a failed login could not be written, or
/// was not tried, in the pause after that (#383) or because too many accounts were refused within the
/// same minute (#395). The log says so at most once a minute.
pub(crate) fn note_audit_gap(state: &AppState) {
    if let Some(suppressed) = state.audit_gap_log().admit() {
        log_audit_gap(suppressed.saturating_add(1));
    }
}

/// Says how many rows are missing since the last line about it, so that the sum does not wait for the
/// next gap (#395): `at_once` when a pause has just ended, otherwise when a line is due. It is asked
/// after every row that was written and with the periodic purge.
pub(crate) fn flush_audit_gap(state: &AppState, at_once: bool) {
    if let Some(missing) = state.audit_gap_log().flush(at_once) {
        log_audit_gap(missing);
    }
}

fn log_audit_gap(missing: u64) {
    tracing::error!(
        target: "stuffcloud::security",
        missing,
        "the audit log has a gap: refused requests or failed logins were not recorded, because a write to the database failed (its cause is in an \"internal error\" line) or too many accounts were refused within a minute; `missing` is at most how many since the last line like this, and every one is counted in stuffcloud_auth_rejections_total"
    );
}

/// Writes the audit row of a refusal that the limit admitted under `key`, and tells the limit what
/// became of it: a row that was not written gives the key back (#367). The refusal stands either way.
fn write_denial(state: &AppState, db: &Database, key: &DenialKey, row: &Row) {
    match db.record_security_event(
        Some(&row.actor),
        row.action,
        row.kind,
        &row.key,
        state.now_millis(),
    ) {
        Ok(()) => flush_audit_gap(state, state.denial_audit().succeeded()),
        Err(error) => {
            state.denial_audit().failed(key);
            // Logs the cause.
            let _logged = Problem::database(&error);
            note_audit_gap(state);
        }
    }
}

/// The rule name of a write that was refused because the API token of its request lost a permission
/// while the request ran (`DbError::PermissionsReduced`, #334).
pub const PERMISSIONS_REDUCED: &str = "permissions_reduced";

/// The rule name of a write that was refused because its account had to set up a second factor by then
/// (`DbError::SecondFactorMissing`, ADR 0077): the same as when the guard refuses.
pub const SECOND_FACTOR_MISSING: &str = Denial::SecondFactorMissing.code();

/// The rule name of a login or a write that was refused because the time to set up a second factor was over by then
/// (`DbError::SecondFactorOverdue`, ADR 0080): the same as when the guard refuses.
pub const SECOND_FACTOR_OVERDUE: &str = Denial::SecondFactorOverdue.code();

/// The rule name of a change or rotation of a token that the requesting token did not make (#317).
pub const FOREIGN_TOKEN: &str = "foreign_token";

/// The rule name of a create, change or rotation of a token that may do more than its issuer, or
/// that would outlive the API token that asks for it.
pub const BEYOND_ISSUER: &str = "beyond_issuer";

/// The rule name of a create, change or rotation that lies beyond the requesting token as it is when
/// the write runs: it was narrowed (also only its expiry) or the other token widened meanwhile.
pub const ISSUER_NARROWED: &str = "issuer_narrowed";

/// The rule name of a request through the admin routes that would issue a person's token.
pub const PERSON_TOKEN: &str = "person_token";

/// The rule name of a change that would take the last usable admin (ADR 0033).
pub const LAST_ADMIN: &str = "last_admin";

/// The rule name of a moderator who bans a moderator or an admin (ADR 0084).
pub const BAN_ABOVE: &str = "ban_above";

/// The rule name of a change of the role or the state of the account that asks for it (ADR 0033).
pub const OWN_ACCOUNT: &str = "own_account";

/// The audit `kind` and the level text of a write that `rule` refused.
fn refused_subject(rule: &str) -> (&'static str, &'static str) {
    if [LAST_ADMIN, OWN_ACCOUNT].contains(&rule) {
        ("admin:users", "write")
    } else if [SECOND_FACTOR_MISSING, SECOND_FACTOR_OVERDUE].contains(&rule) {
        ("account", "use")
    } else {
        ("token", "use")
    }
}

/// Counts a write that was refused by `rule` after the guard had let it in, and writes it to the audit
/// log, with the limit of every other refusal: once a minute per account and rule, whatever the number
/// of its tokens and routes (#342); the row names the token of the refusal that was admitted (ADR 0036).
/// It runs in the blocking job of the write, with the plain handle `db`, so a client that hangs up leaves
/// the same trace (#354). `rule` is one of the names above,
/// never anything from the request.
pub(crate) fn note_refused_write(
    state: &AppState,
    db: &Database,
    refused: &Refused,
    rule: &'static str,
) {
    state.metrics().record_rejection(rule);
    let key = (refused.user_id, None, rule, None);
    if admit_denial(state, key) {
        let (kind, level) = refused_subject(rule);
        let row = Row {
            actor: refused.actor.clone(),
            action: ACCESS_DENIED,
            kind,
            key: format!("{level}:{rule}"),
        };
        write_denial(state, db, &key, &row);
    }
}

/// The problem document for a refusal. The detail names the permission, which is public
/// (`docs/api/permissions.md`), never anything about the account, except to a browser session
/// that has to set up a second factor (`by_token`: an API token sent the request).
#[must_use]
pub fn problem_for(denial: Denial, requirement: Requirement, by_token: bool) -> Problem {
    let needed = requirement.label();
    match denial {
        Denial::Unauthenticated if requirement == Requirement::EditLink => Problem::with_detail(
            ProblemKind::Unauthenticated,
            "this needs the edit link of a text: its secret goes into the header Authorization, after the word EditLink",
        ),
        Denial::Unauthenticated if requirement == Requirement::SiteKey => Problem::with_detail(
            ProblemKind::Unauthenticated,
            "this needs the key of a site that was made without an account: it goes into the header Authorization, after the word SiteKey",
        ),
        Denial::Unauthenticated => Problem::with_detail(
            ProblemKind::Unauthenticated,
            format!("this needs a login or an API token ({needed})"),
        ),
        Denial::InsufficientRole => Problem::with_detail(
            ProblemKind::Forbidden,
            format!("the role of this account does not have the permission {needed}"),
        ),
        Denial::MissingScope => Problem::with_detail(
            ProblemKind::Forbidden,
            format!("the API token has no scope that grants {needed}"),
        ),
        Denial::ServiceSession => Problem::with_detail(
            ProblemKind::Forbidden,
            "service accounts have no interactive session; use an API token",
        ),
        Denial::SessionRequired => Problem::with_detail(
            ProblemKind::Forbidden,
            "this needs a browser session, not an API token",
        ),
        Denial::StepUpRequired => Problem::with_detail(
            ProblemKind::StepUpRequired,
            format!(
                "this needs a recent confirmation of your password or a passkey: POST /api/v1/auth/step-up or /api/v1/auth/step-up/passkey first ({needed})"
            ),
        ),
        Denial::SecondFactorMissing => Problem::factor_missing(by_token),
        Denial::SecondFactorOverdue => Problem::factor_overdue(),
        Denial::ProviderLoginRequired => Problem::provider_login_required(),
    }
}

/// The routes and the OpenAPI operations do not match.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RouteMismatch(pub Vec<String>);

impl fmt::Display for RouteMismatch {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "route policies do not match the OpenAPI document: {}",
            self.0.join("; ")
        )
    }
}

impl std::error::Error for RouteMismatch {}

/// The operations of an OpenAPI document as `(METHOD, path)`.
#[must_use]
pub fn operations(document: &Document) -> BTreeSet<(String, String)> {
    const METHODS: [&str; 8] = [
        "get", "put", "post", "delete", "options", "head", "patch", "trace",
    ];
    let value = serde_json::to_value(document).unwrap_or(Value::Null);
    let mut found = BTreeSet::new();
    if let Some(paths) = value.get("paths").and_then(Value::as_object) {
        for (path, item) in paths {
            if let Some(item) = item.as_object() {
                for method in item.keys().filter(|key| METHODS.contains(&key.as_str())) {
                    let _new = found.insert((method.to_ascii_uppercase(), path.clone()));
                }
            }
        }
    }
    found
}

/// Checks that every operation of the document has a declared policy and every declared route
/// is in the document, and that no route is declared twice.
///
/// # Errors
///
/// [`RouteMismatch`] listing every difference.
pub fn verify(declared: &[Declared], document: &Document) -> Result<(), RouteMismatch> {
    let documented = operations(document);
    let routed: BTreeSet<(String, String)> = declared
        .iter()
        .map(|route| (route.method.as_str().to_owned(), route.path.clone()))
        .collect();
    let mut problems = Vec::new();
    if routed.len() != declared.len() {
        problems.push("a route is declared twice".to_owned());
    }
    for (method, path) in documented.difference(&routed) {
        problems.push(format!(
            "{method} {path} is documented but declares no policy"
        ));
    }
    for (method, path) in routed.difference(&documented) {
        problems.push(format!("{method} {path} is routed but not in the document"));
    }
    if problems.is_empty() {
        Ok(())
    } else {
        Err(RouteMismatch(problems))
    }
}

/// Whether a role has a permission, as `yes` or `no` for the documents.
fn yes_no(value: bool) -> &'static str {
    if value { "yes" } else { "no" }
}

/// The text of `docs/api/permissions.md`: the permission matrix and the route table.
#[must_use]
pub fn permissions_markdown(declared: &[Declared]) -> String {
    let mut out = String::from(
        "# Permissions\n\
         \n\
         Generated by `stuffcloud-app permissions` from the permission matrix\n\
         (`crates/core/src/policy.rs`) and the route table (`crates/app/src/server.rs`); a test\n\
         fails when this file is stale. SPEC 6 and 10.4 explain the rules.\n\
         \n\
         ## Matrix\n\
         \n\
         A token has what its scopes grant and its owner's role also has; `write` includes `read`\n\
         of the same area. A service account has tokens only, never a session.\n\
         \n\
         | Permission (also the token scope) | Anonymous | User | Moderator | Admin |\n\
         |---|---|---|---|---|\n",
    );
    for permission in Permission::all() {
        let grant = grant(permission);
        let cells: Vec<&str> = std::iter::once(grant.anonymous)
            .chain(
                [Role::User, Role::Moderator, Role::Admin]
                    .into_iter()
                    .map(|role| role >= grant.role),
            )
            .map(yes_no)
            .collect();
        let _line = writeln!(out, "| `{permission}` | {} |", cells.join(" | "));
    }
    out.push_str(
        "\n\
         ## Routes\n\
         \n\
         Every operation of the OpenAPI document declares one requirement: `public` (nobody has to\n\
         log in), `session` (a browser session of a person; no token, no anonymous client) or a\n\
         permission from the matrix. `with an account` means that an anonymous client never passes,\n\
         whatever the matrix grants it. `with step-up` means a browser session that has confirmed its\n\
         password (and second factor) or a passkey in the last five minutes, by logging in, by\n\
         `POST /api/v1/auth/step-up` or `POST /api/v1/auth/step-up/passkey`; an older session gets 403 `step-up-required`, a token never\n\
         passes (A-05, ADR 0020). `with step-up for a session` (creating, changing and rotating\n\
         API tokens, and the role of a service account, which wakes its tokens) asks the same of a\n\
         browser session, while an API token passes with the permission; the tokens it makes hold\n\
         only what it has itself (A-08, ADR 0023, ADR 0046). `edit link` is the edit link of a text: only whoever has it\n\
         passes, for that text, and no account does, whatever its role (ADR 0069). `site key`\n\
         is the key of a site without an account: only whoever has it passes, for that site and from the local network (ADR 0083).\n\
         \n\
         `Body` is the largest JSON document that a route takes; a larger one is 413 `payload-too-large`.\n\
         `STUFFCLOUD_MAX_BODY_BYTES` can only lower it. `its own`: files, archives and texts of sites, which have\n\
         limits of their own (`GET /api/v1/hosting`, ADR 0057, ADR 0065, ADR 0067). `none`: a body is not read.\n\
         \n\
         `Without the factor`: whether the route stays open to a browser session whose account needs a second factor and\n\
         has none (settings group `second-factor`, ADR 0077). Every other route answers 403 `second-factor-setup-required`\n\
         then, and an API token of such an account passes public routes only. `until locked`: only as long as the account has\n\
         time to set one up (`deadline_days`, ADR 0080); after that the answer is 403 `second-factor-overdue`.\n\
         \n\
         An account that logs in through the provider only (`PUT /api/v1/admin/users/{login}/sign-in`, ADR 0081) can be used for\n\
         `access_days` after its last login there (settings group `provider-only`). Then its sessions are over, and its API\n\
         tokens pass public routes only: every other one answers 403 `provider-login-required` until the next login.\n\
         \n\
         | Method | Path | Requirement | Body | Without the factor |\n\
         |---|---|---|---|---|\n",
    );
    let mut routes: Vec<&Declared> = declared.iter().collect();
    routes.sort_by(|a, b| {
        (a.path.as_str(), a.method.as_str()).cmp(&(b.path.as_str(), b.method.as_str()))
    });
    for route in routes {
        let requirement = match route.requirement {
            Requirement::Permit(permission) => format!("`{permission}`"),
            Requirement::Account(permission) => format!("`{permission}` with an account"),
            Requirement::StepUp(permission) => format!("`{permission}` with step-up"),
            Requirement::Issue(permission) => {
                format!("`{permission}`, with step-up for a session")
            }
            other => other.label(),
        };
        let _line = writeln!(
            out,
            "| {} | `{}` | {requirement} | {} | {} |",
            route.method,
            route.path,
            route.takes.label(),
            match (route.requirement, route.open_to) {
                (Requirement::Public, _) | (_, Hold::Locked | Hold::AwaitsProvider) => "yes",
                (_, Hold::SettingUp) => "until locked",
                (_, Hold::None) => "no",
            }
        );
    }
    out
}

#[cfg(test)]
mod tests {
    use stuffcloud_core::policy::Account;
    use stuffcloud_core::scope::{Area, Level};

    use super::*;

    fn declared(method: Method, path: &str, requirement: Requirement) -> Declared {
        Declared {
            method,
            // The document has no name for a part that goes over several segments.
            path: path.replace("{*", "{"),
            requirement,
            open_to: Hold::None,
            takes: Takes::Nothing,
        }
    }

    fn write_settings() -> Requirement {
        Requirement::Permit(Permission::new(Area::AdminSettings, Level::Write))
    }

    #[test]
    fn a_refused_write_is_named_like_a_refusal_of_the_guard() {
        let accounts = Requirement::StepUp(Permission::new(Area::AdminUsers, Level::Write));
        for rule in [LAST_ADMIN, OWN_ACCOUNT] {
            assert_eq!(refused_subject(rule), audit_subject(accounts), "{rule}");
        }
        for rule in [SECOND_FACTOR_MISSING, SECOND_FACTOR_OVERDUE] {
            assert_eq!(refused_subject(rule), ("account", "use"), "{rule}");
        }
        for rule in [
            PERMISSIONS_REDUCED,
            FOREIGN_TOKEN,
            BEYOND_ISSUER,
            ISSUER_NARROWED,
            PERSON_TOKEN,
        ] {
            assert_eq!(refused_subject(rule), ("token", "use"), "{rule}");
        }
    }

    #[test]
    fn the_matrix_policy_is_the_core_decision() {
        let admin = Account {
            login: "a",
            kind: stuffcloud_core::session::UserKind::Person,
            role: Role::Admin,
        };
        assert_eq!(
            MatrixPolicy.decide(
                &Subject::Session(admin),
                write_settings().into(),
                Hold::None
            ),
            Decision::Allow
        );
        assert_eq!(
            MatrixPolicy.decide(
                &Subject::Session(admin),
                write_settings().into(),
                Hold::SettingUp
            ),
            Decision::Deny(Denial::SecondFactorMissing)
        );
        assert_eq!(
            MatrixPolicy.decide(
                &Subject::Session(admin),
                write_settings().into(),
                Hold::Locked
            ),
            Decision::Deny(Denial::SecondFactorOverdue)
        );
        assert_eq!(
            MatrixPolicy.decide(&Subject::Anonymous, write_settings().into(), Hold::Locked),
            Decision::Deny(Denial::Unauthenticated)
        );
    }

    /// The row of a token that is not the caller's.
    fn row(actor: &str) -> Row {
        Row {
            actor: actor.to_owned(),
            action: ACCESS_DENIED,
            kind: "token",
            key: "use:foreign_token".to_owned(),
        }
    }

    /// #367: a row that could not be written gives its key back, and the first one that is written ends
    /// the pause that this starts.
    #[test]
    fn a_written_row_ends_the_pause_after_a_failed_one() {
        let state = crate::state::tests::state_without_schema();
        let db = state.database();
        let before = std::time::Instant::now();
        let key: DenialKey = (7, None, FOREIGN_TOKEN, None);
        assert!(state.denial_audit().admit(key));
        // There is no table yet.
        write_denial(&state, &db, &key, &row("user:7/token:3"));
        assert!(!state.denial_audit().admit_at(key, before));
        let _version = db.migrate().unwrap();
        write_denial(&state, &db, &key, &row("user:7/token:3"));
        let rows: Vec<_> = db
            .audit_log()
            .unwrap()
            .into_iter()
            .map(|row| (row.actor, row.action, row.kind, row.key))
            .collect();
        let written = (
            Some("user:7/token:3".to_owned()),
            ACCESS_DENIED.to_owned(),
            "token".to_owned(),
            "use:foreign_token".to_owned(),
        );
        assert_eq!(rows, [written]);
        assert!(state.denial_audit().admit_at(key, before));
    }

    /// #383: a refusal that finds the pause after a failed write is missing from the audit log, and
    /// the log says so once a minute; one that was recorded a moment ago is not missing.
    #[test]
    fn a_row_that_is_not_tried_in_the_pause_is_a_noted_gap() {
        let state = crate::state::tests::state();
        let db = state.database();
        let refuse = |user_id| {
            let refused = Refused {
                user_id,
                actor: actor(user_id),
                by_token: false,
            };
            note_refused_write(&state, &db, &refused, FOREIGN_TOKEN);
        };
        refuse(7);
        refuse(7);
        state.denial_audit().failed(&(8, None, FOREIGN_TOKEN, None));
        refuse(9);
        let log = state.audit_gap_log();
        assert_eq!(log.admit(), None, "the gap had its line");
        // Held back since: only the question of this test.
        let later = std::time::Instant::now() + crate::state::AUDIT_GAP_LOG_INTERVAL;
        assert_eq!(log.admit_at(later), Some(1));
        assert_eq!(db.audit_log().unwrap().len(), 1);
    }

    /// #395: with as many accounts refused within a minute as the limit remembers, the next one has no
    /// row and no pause either. That is a gap like any other.
    #[test]
    fn a_row_that_finds_the_limit_full_is_a_noted_gap() {
        let state = crate::state::tests::state();
        let first = i64::try_from(crate::state::DENIAL_AUDIT_CAPACITY).unwrap();
        for user_id in 0..first {
            assert!(admit_denial(&state, (user_id, None, FOREIGN_TOKEN, None)));
        }
        assert!(!admit_denial(&state, (0, None, FOREIGN_TOKEN, None)));
        let log = state.audit_gap_log();
        assert_eq!(log.flush(true), None, "nothing is missing yet");
        assert!(!admit_denial(&state, (first, None, FOREIGN_TOKEN, None)));
        assert!(!admit_denial(&state, (first, None, FOREIGN_TOKEN, None)));
        assert_eq!(log.flush(true), Some(1), "the first one had its line");
    }

    /// #395: the first line says 1. What is missed after it is said when the pause ends, not with the
    /// next gap, which may never come.
    #[test]
    fn the_end_of_a_pause_says_how_many_rows_are_missing() {
        let state = crate::state::tests::state();
        let db = state.database();
        let key = |user_id| (user_id, None, FOREIGN_TOKEN, None);
        state.denial_audit().failed(&key(1));
        for user_id in 2..5 {
            assert!(!admit_denial(&state, key(user_id)));
        }
        write_denial(&state, &db, &key(1), &row("user:1"));
        assert_eq!(state.audit_gap_log().flush(true), None, "it was said");
        // Without a pause that ended, the next line waits for its minute.
        note_audit_gap(&state);
        write_denial(&state, &db, &key(1), &row("user:1"));
        assert_eq!(state.audit_gap_log().flush(true), Some(1));
    }

    /// ADR 0036, addendum for #395: the row of a minute names the token that was refused first in it.
    /// While one is refused all the time, another one of the account is counted and not named.
    #[test]
    fn a_token_that_is_refused_all_the_time_hides_another_one_of_the_account() {
        let state = crate::state::tests::state();
        let db = state.database();
        let refuse = |token_id| {
            let refused = Refused {
                user_id: 7,
                actor: token_actor(7, token_id),
                by_token: false,
            };
            note_refused_write(&state, &db, &refused, FOREIGN_TOKEN);
        };
        // The minute is over: the key is free again, without a pause.
        let next_minute = || {
            state.denial_audit().failed(&(7, None, FOREIGN_TOKEN, None));
            let _paused = state.denial_audit().succeeded();
        };
        for _ in 0..2 {
            refuse(3);
            refuse(4);
            next_minute();
        }
        refuse(4);
        let actors: Vec<_> = db
            .audit_log()
            .unwrap()
            .into_iter()
            .filter_map(|row| row.actor)
            .collect();
        assert_eq!(
            actors,
            ["user:7/token:3", "user:7/token:3", "user:7/token:4"]
        );
        assert_eq!(state.audit_gap_log().admit(), Some(0), "no gap was noted");
    }

    #[test]
    fn what_is_audited_about_a_refused_attempt() {
        for (attempt, subject) in [
            (
                Attempt::StepUpPassword,
                ("session", "step_up:wrong_password"),
            ),
            (
                Attempt::StepUpPasskey,
                ("session", "step_up:passkey_failed"),
            ),
            (
                Attempt::PasswordChange,
                ("session", "password:wrong_password"),
            ),
            (Attempt::NewPasskey, ("passkey", "add:passkey_failed")),
            (Attempt::ExistingPasskey, ("passkey", "add:passkey_exists")),
        ] {
            assert_eq!(attempt.subject(), subject);
        }
    }

    /// The write that fails is a gap too, before anybody meets the pause.
    #[test]
    fn a_row_that_could_not_be_written_is_a_noted_gap() {
        for (state, gap) in [
            (crate::state::tests::state_without_schema(), true),
            (crate::state::tests::state(), false),
        ] {
            let key: DenialKey = (7, None, FOREIGN_TOKEN, None);
            let db = state.database();
            write_denial(&state, &db, &key, &row("user:7"));
            assert_eq!(state.audit_gap_log().admit().is_none(), gap);
        }
    }

    #[test]
    fn what_is_audited_about_a_requirement() {
        assert_eq!(audit_subject(write_settings()), ("admin:settings", "write"));
        assert_eq!(
            audit_subject(Requirement::Permit(Permission::new(
                Area::Moderation,
                Level::Read
            ))),
            ("moderation", "read")
        );
        assert_eq!(audit_subject(Requirement::Session), ("session", "use"));
        assert_eq!(audit_subject(Requirement::Public), ("public", "use"));
        let tokens = Permission::new(Area::Tokens, Level::Write);
        assert_eq!(
            audit_subject(Requirement::StepUp(tokens)),
            ("tokens", "write")
        );
        assert_eq!(
            audit_subject(Requirement::Issue(tokens)),
            ("tokens", "write")
        );
    }

    #[test]
    fn every_denial_has_its_status_and_a_detail() {
        let needed = write_settings();
        let cases = [
            (
                Denial::Unauthenticated,
                ProblemKind::Unauthenticated,
                "this needs a login or an API token (admin:settings:write)",
            ),
            (
                Denial::InsufficientRole,
                ProblemKind::Forbidden,
                "the role of this account does not have the permission admin:settings:write",
            ),
            (
                Denial::MissingScope,
                ProblemKind::Forbidden,
                "the API token has no scope that grants admin:settings:write",
            ),
            (
                Denial::ServiceSession,
                ProblemKind::Forbidden,
                "service accounts have no interactive session; use an API token",
            ),
            (
                Denial::SessionRequired,
                ProblemKind::Forbidden,
                "this needs a browser session, not an API token",
            ),
        ];
        for (denial, kind, detail) in cases {
            let problem = problem_for(denial, needed, false);
            assert_eq!(problem.kind(), kind, "{denial:?}");
            assert_eq!(problem.body().detail.as_deref(), Some(detail), "{denial:?}");
        }
        assert_eq!(
            problem_for(Denial::Unauthenticated, Requirement::Session, false)
                .body()
                .detail
                .as_deref(),
            Some("this needs a login or an API token (session)")
        );
    }

    #[test]
    fn the_operations_of_the_document() {
        let found = operations(&crate::openapi::document());
        assert!(found.contains(&("GET".to_owned(), "/healthz".to_owned())));
        assert!(found.contains(&(
            "PUT".to_owned(),
            "/api/v1/settings/reserved-names".to_owned()
        )));
        assert!(found.contains(&("DELETE".to_owned(), "/api/v1/auth/sessions".to_owned())));
        // Only operations: no parameters or summaries, no other keys of a path item.
        for (method, _path) in &found {
            assert!(
                [
                    "GET", "PUT", "POST", "DELETE", "OPTIONS", "HEAD", "PATCH", "TRACE"
                ]
                .contains(&method.as_str()),
                "{method}"
            );
        }
    }

    #[test]
    fn a_declaration_for_every_operation_passes() {
        let all: Vec<Declared> = operations(&crate::openapi::document())
            .into_iter()
            .map(|(method, path)| {
                declared(
                    Method::from_bytes(method.as_bytes()).unwrap(),
                    &path,
                    Requirement::Public,
                )
            })
            .collect();
        assert_eq!(verify(&all, &crate::openapi::document()), Ok(()));
    }

    #[test]
    fn an_operation_without_a_policy_is_reported() {
        let mut all: Vec<Declared> = operations(&crate::openapi::document())
            .into_iter()
            .map(|(method, path)| {
                declared(
                    Method::from_bytes(method.as_bytes()).unwrap(),
                    &path,
                    Requirement::Public,
                )
            })
            .collect();
        let removed = all.remove(0);
        let error = verify(&all, &crate::openapi::document()).unwrap_err();
        assert_eq!(
            error.0,
            [format!(
                "{} {} is documented but declares no policy",
                removed.method, removed.path
            )]
        );
        assert!(
            error
                .to_string()
                .starts_with("route policies do not match the OpenAPI document: ")
        );
    }

    #[test]
    fn a_route_outside_the_document_and_a_double_declaration_are_reported() {
        let mut all: Vec<Declared> = operations(&crate::openapi::document())
            .into_iter()
            .map(|(method, path)| {
                declared(
                    Method::from_bytes(method.as_bytes()).unwrap(),
                    &path,
                    Requirement::Public,
                )
            })
            .collect();
        all.push(declared(
            Method::POST,
            "/api/v1/undocumented",
            Requirement::Public,
        ));
        let error = verify(&all, &crate::openapi::document()).unwrap_err();
        assert_eq!(
            error.0,
            ["POST /api/v1/undocumented is routed but not in the document"]
        );
        let twice = all[0].clone();
        let _dropped = all.pop();
        all.push(twice);
        let error = verify(&all, &crate::openapi::document()).unwrap_err();
        assert_eq!(error.0, ["a route is declared twice"]);
    }

    #[test]
    fn the_markdown_lists_the_matrix_and_the_routes() {
        let text = permissions_markdown(&[
            Declared {
                takes: Takes::Json(16 * 1024),
                ..declared(Method::PUT, "/b", write_settings())
            },
            declared(Method::GET, "/b", Requirement::Public),
            Declared {
                open_to: Hold::Locked,
                ..declared(Method::DELETE, "/a", Requirement::Session)
            },
            Declared {
                open_to: Hold::SettingUp,
                ..declared(Method::POST, "/a", Requirement::Session)
            },
            declared(
                Method::POST,
                "/c",
                Requirement::StepUp(Permission::new(Area::Account, Level::Write)),
            ),
            declared(
                Method::PUT,
                "/d",
                Requirement::Issue(Permission::new(Area::Tokens, Level::Write)),
            ),
        ]);
        assert!(text.starts_with("# Permissions\n\nGenerated by `stuffcloud-app permissions`"));
        assert!(text.contains("| `sites:read` | no | yes | yes | yes |\n"));
        assert!(text.contains("| `sites:write` | yes | yes | yes | yes |\n"));
        assert!(text.contains("| `admin:blocklist:write` | no | no | yes | yes |\n"));
        assert!(text.contains("| `admin:settings:write` | no | no | no | yes |\n"));
        assert!(text.contains("| `moderation:read` | no | no | yes | yes |\n"));
        assert!(text.ends_with(
            "| Method | Path | Requirement | Body | Without the factor |\n|---|---|---|---|---|\n\
             | DELETE | `/a` | session | none | yes |\n\
             | POST | `/a` | session | none | until locked |\n\
             | GET | `/b` | public | none | yes |\n\
             | PUT | `/b` | `admin:settings:write` | 16 KiB | no |\n\
             | POST | `/c` | `account:write` with step-up | none | no |\n\
             | PUT | `/d` | `tokens:write`, with step-up for a session | none | no |\n"
        ));
        assert_eq!(text.matches("\n| `").count(), 20);
    }

    #[test]
    fn yes_and_no() {
        assert_eq!(yes_no(true), "yes");
        assert_eq!(yes_no(false), "no");
    }
}
