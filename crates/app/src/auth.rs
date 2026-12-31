//! Authentication of every request: session cookies and the CSRF checks (A-02, SPEC 5.5,
//! ADR 0009 decision 8, ADR 0005 addendum).
//!
//! [`authenticate`] runs before every route (unknown ones included):
//!
//! 1. The `Authorization` header is sorted by [`stuffcloud_core::authorization::classify`].
//!    Exactly one well-formed `Bearer` credential is an API client (tokens, A-08 #38): cookies
//!    are ignored completely and no CSRF check applies, because a browser cannot add that
//!    header to a cross-site request without a CORS preflight, which the app never allows. The
//!    credential must be an API token secret ([`stuffcloud_core::api_token::ApiSecret`]) whose
//!    hash names a live token in the database, read on every request (no cache, so a revoked or
//!    expired token is refused at once); anything else is refused with 401, never read as
//!    anonymous. A token that sends more than its pace allows ([`crate::tokens::TOKEN_PACE`]) is
//!    answered 429 with `Retry-After`. An address that sent too many tokens that are none
//!    ([`crate::throttle::TOKEN_GUESS_RULE`]) gets a 429 without a lookup too, unless the token is
//!    one of the live ones ([`crate::tokens::LiveTokens`]): a stranger behind the same address
//!    never locks a valid token out (#300). The secret is never logged, audited or echoed. Any
//!    other scheme (`Basic`, `Digest`, `Negotiate`, ...) is ignored and the request is handled
//!    as if it had no `Authorization` header: browsers attach those credentials on their own,
//!    also to cross-site form posts (a proxy in front of the app may ask for them), so they
//!    prove nothing about who started the request (#134). A malformed `Bearer` header or
//!    several `Authorization` headers are refused with 401, never read as anonymous. The scheme
//!    `EditLink` carries the edit link of a text (ADR 0069): it passes step 2 like a browser, is looked up by the hash
//!    of its secret, and the cookies count for nothing. One that opens no text is refused with 401. The scheme `SiteKey` carries the key of a
//!    site that was made without an account (ADR 0083) and is treated the same way; it works from the local network only (403).
//! 2. Otherwise a state-changing request (any method other than `GET`, `HEAD`, `OPTIONS`) must
//!    pass [`stuffcloud_core::csrf::check`]: `Origin` equal to the app origin, `Sec-Fetch-Site`
//!    `same-origin` when present, and the `X-CSRF-Token` header equal to the CSRF cookie. This
//!    holds with and without a session, so the login form is protected too.
//! 3. The session cookie `__Host-stuffcloud-session` (only that exact name; see
//!    [`stuffcloud_core::cookie`]) is looked up by the hash of its token. A valid session
//!    becomes [`Authentication::Session`]; for a state-changing request its stored CSRF hash
//!    must match the token of step 2. A malformed or ambiguous session cookie, and one whose
//!    session has just expired, is cleared in the response (`clear_stale_cookie`), unless the
//!    response sets the session cookie itself (a login, a registration, the second login step,
//!    a rotation): a browser applies `Set-Cookie` headers in order, so a clear after the new
//!    cookie would delete the session the response just started (#308). A well-formed token that
//!    names no session is not cleared: that is what a request still in flight with the old token
//!    presents after a rotation or a new login, and a browser deletes a cookie by name, so its
//!    clear would delete the replacement cookie the browser stored in the meantime (#308). Such a
//!    token authenticates nothing; the browser drops it at its `Max-Age` or on the next clear.
//!    An expired session is cleared only by a lookup that finds it before the periodic purge
//!    (every 10 minutes, [`crate::maintenance`]) deletes it; after that its token names no
//!    session and stays until its `Max-Age`, which is harmless for the same reason.
//!
//! Every `Set-Cookie` of the app is built here from [`SESSION_COOKIE`], [`CSRF_COOKIE`] and [`PROVIDER_COOKIE`]
//! (`__Host-`, `Secure`, `Path=/`, `HttpOnly`, never `Domain`) and is a
//! [`stuffcloud_core::cookie::SetCookie`], the only type the helper that adds a `Set-Cookie` header takes;
//! `scripts/ci/check_cookies.py` fails the build if another file sets a cookie.
//!
//! Every refusal is counted in `stuffcloud_auth_rejections_total{reason}`; the log line for it
//! is rate limited ([`crate::sampler::LogSampler`]), so a client cannot flood the log.

use axum::body::Body;
use axum::extract::{Request, State};
use axum::http::header::{AUTHORIZATION, COOKIE, ORIGIN, SET_COOKIE};
use axum::http::request::Parts;
use axum::http::{HeaderMap, HeaderName, HeaderValue};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use stuffcloud_core::api_token::ApiSecret;
use stuffcloud_core::authorization::{Authorization, classify};
use stuffcloud_core::client_ip::Bucket;
use stuffcloud_core::cookie::{HostCookie, Lookup, SameSite, SetCookie, lookup};
use stuffcloud_core::csrf::{
    CSRF_HEADER, CsrfPass, CsrfRefusal, CsrfRequest, Origin, check, may_bind_token,
};
use stuffcloud_core::oidc_login::FLOW_TTL_MS;
use stuffcloud_core::policy::{Account, Hold, Subject, effective};
use stuffcloud_core::scope::Scopes;
use stuffcloud_core::second_factor::fresh_until;
use stuffcloud_core::session::Timeouts;
use stuffcloud_core::token::{TOKEN_BYTES, Token, constant_time_eq};
use stuffcloud_db::auth::{LOGIN_REFUSED, USER_KIND, actor, session_actor, token_actor};
use stuffcloud_db::{
    ActingKey, ActingLink, ActingSession, ActingToken, Credential, DbError, NewSession,
    PresentedSession, Rotation, Session, SessionLookup, TokenHash, TokenLookup, User,
    edit_link_actor, site_key_actor, token_hash,
};

use crate::accounts::client_of;
use crate::problem::{Problem, ProblemKind};
use crate::state::AppState;
use crate::strangers::{Stranger, admit_stranger};

/// The session cookie. `SameSite=Lax` keeps the login on links into the app; it is not
/// counted as a CSRF defence (SPEC 5.5).
pub const SESSION_COOKIE: HostCookie =
    match HostCookie::new("__Host-stuffcloud-session", SameSite::Lax) {
        Some(cookie) => cookie,
        None => unreachable!(),
    };

/// The CSRF cookie (double submit; bound to the session once there is one).
pub const CSRF_COOKIE: HostCookie =
    match HostCookie::new("__Host-stuffcloud-csrf", SameSite::Strict) {
        Some(cookie) => cookie,
        None => unreachable!(),
    };

/// The metric label of a request refused for its `Authorization` header.
pub const INVALID_AUTHORIZATION: &str = "invalid_authorization";

/// The metric label of a request whose bearer token is no live API token.
pub const INVALID_TOKEN: &str = "invalid_token";

/// The metric label of a request refused because its token exceeded its pace.
pub const TOKEN_RATE: &str = "token_rate";

/// The metric label of a request refused because its address sent too many unknown tokens.
pub const TOKEN_GUESSES: &str = "token_guesses";

/// The metric label of a request whose edit link opens no text.
pub const INVALID_EDIT_LINK: &str = "invalid_edit_link";

/// The metric label of a request whose site key opens no site.
pub const INVALID_SITE_KEY: &str = "invalid_site_key";

/// The metric label of a login refused for a service account.
pub const SERVICE_LOGIN: &str = "service_login";

/// The `Sec-Fetch-Site` request header.
const SEC_FETCH_SITE: HeaderName = HeaderName::from_static("sec-fetch-site");

/// What the app needs to know for authentication.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuthSettings {
    /// The origin of the app address; state-changing requests must name it in `Origin`.
    pub app_origin: Origin,
    /// Session lifetimes.
    pub timeouts: Timeouts,
    /// The most sessions an account may hold; a login beyond it ends the oldest (A-03).
    pub max_sessions: usize,
}

/// An API token that was accepted: its owner (as stored now, so a role change takes effect at
/// once), the scopes it has now, its id and its expiry (A-07, A-08 #38). Never its secret.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApiCaller {
    /// The account the token belongs to.
    pub owner: User,
    /// What the token may do (within its owner's role).
    pub scopes: Scopes,
    /// The token's internal id (its rate limit is kept per id).
    pub token_id: i64,
    /// When the token expires (Unix milliseconds; `None`: never). A token issues only tokens
    /// that expire no later.
    pub expires_at: Option<i64>,
    /// The hash of the secret the request authenticated with: a write of a token selects the
    /// token by id and this hash in its transaction, so a token rotated, revoked or expired
    /// while the request ran does nothing (#317).
    pub token_hash: TokenHash,
    /// Whether the owner lacks the second factor it needs, as stored now (ADR 0077).
    pub owner_lacks_factor: bool,
    /// Whether the owner logs in through the provider only and has to do so again before the token works, as stored now (ADR 0081).
    pub awaits_provider: bool,
}

/// An edit link that opens a text (ADR 0069). Never its secret, and nobody knows who has it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EditCaller {
    /// The site of the text.
    pub site: i64,
    /// The account of the site: its limits and rights count.
    pub owner_id: i64,
    /// The hash of the secret, which every write looks up again.
    pub token_hash: TokenHash,
}

/// The key of a site that was made without an account (ADR 0083). Never its secret, and nobody knows who has it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeyCaller {
    /// The site: the only one that the key is for.
    pub site: i64,
    /// The hash of the secret, which every write looks up again.
    pub token_hash: TokenHash,
    /// Whose paces and places the request takes.
    pub client: Stranger,
}

/// Who sent a request. Every request that passed [`authenticate`] carries one as an
/// extension; a handler reads it with [`Authentication::of`], and the access policy turns it
/// into a [`Subject`] ([`Authentication::subject`]).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Authentication {
    /// No valid session and no token.
    #[default]
    Anonymous,
    /// A valid browser session.
    Session(Session),
    /// A valid API token (A-08).
    Token(ApiCaller),
    /// The edit link of a text. A session that came along counts for nothing.
    EditLink(EditCaller),
    /// The key of a site without an account. A session that came along counts for nothing.
    SiteKey(KeyCaller),
}

/// The account as the policy sees it.
fn account_of(user: &User) -> Account<'_> {
    Account {
        login: &user.login,
        kind: user.kind,
        role: user.role,
    }
}

impl Authentication {
    /// The authentication of a request; [`Authentication::Anonymous`] when the middleware did
    /// not run.
    #[must_use]
    pub fn of(parts: &Parts) -> Self {
        parts.extensions.get::<Self>().cloned().unwrap_or_default()
    }

    /// The session, if there is one.
    #[must_use]
    pub const fn session(&self) -> Option<&Session> {
        match self {
            Self::Anonymous | Self::Token(_) | Self::EditLink(_) | Self::SiteKey(_) => None,
            Self::Session(session) => Some(session),
        }
    }

    /// The account behind the request: the owner of the session or of the token.
    #[must_use]
    pub const fn user(&self) -> Option<&User> {
        match self {
            Self::Anonymous | Self::EditLink(_) | Self::SiteKey(_) => None,
            Self::Session(session) => Some(&session.user),
            Self::Token(caller) => Some(&caller.owner),
        }
    }

    /// The audit actor of a write by this request: the account and the credential it used,
    /// `user:<id>/session` for a browser session and `user:<id>/token:<token id>` for an API
    /// token (internal ids only), so a write of a leaked token can be told from the person's
    /// own and traced to the token to revoke (#299), `site:<id>/edit-link` for the edit link of a text
    /// and `site:<id>/key` for the key of a site without an account. `None` for an anonymous request.
    #[must_use]
    pub fn actor(&self) -> Option<String> {
        match self {
            Self::Anonymous => None,
            Self::Session(session) => Some(session_actor(session.user.id)),
            Self::Token(caller) => Some(token_actor(caller.owner.id, caller.token_id)),
            Self::EditLink(caller) => Some(edit_link_actor(caller.site)),
            Self::SiteKey(caller) => Some(site_key_actor(caller.site)),
        }
    }

    /// What the store checks again inside every write of this request ([`AppState::db_as`], #327):
    /// that the session or token is still there, and that a token may still do everything it could
    /// when the request was authenticated (#334).
    /// `None` for an anonymous request, which has nothing that could end.
    #[must_use]
    pub fn credential(&self, timeouts: &Timeouts) -> Option<Credential> {
        match self {
            Self::Anonymous => None,
            Self::EditLink(caller) => Some(Credential::EditLink(ActingLink {
                site: caller.site,
                token_hash: caller.token_hash,
            })),
            Self::SiteKey(caller) => Some(Credential::SiteKey(ActingKey {
                site: caller.site,
                token_hash: caller.token_hash,
            })),
            Self::Session(session) => Some(Credential::Session(ActingSession {
                id: session.id,
                token_hash: session.token_hash,
                expires_at: session.created_at.saturating_add(timeouts.absolute_ms),
                held: session.hold,
            })),
            Self::Token(caller) => Some(Credential::Token {
                token: ActingToken {
                    id: caller.token_id,
                    hash: caller.token_hash,
                },
                permissions: Scopes::of(effective(&Subject::Token {
                    owner: account_of(&caller.owner),
                    scopes: &caller.scopes,
                })),
                lacked_factor: caller.owner_lacks_factor,
            }),
        }
    }

    /// What is left to the account behind the request for lack of a second factor or of a login through the provider, as stored now
    /// (ADR 0077, ADR 0080, ADR 0081). An edit link or the key of a site says nothing about who has it, so it lacks none. A token does nothing in either
    /// case, so nobody asks which of the two it is.
    #[must_use]
    pub const fn hold(&self) -> Hold {
        match self {
            Self::Session(session) => session.hold,
            Self::Token(caller) if caller.awaits_provider => Hold::AwaitsProvider,
            Self::Token(caller) if caller.owner_lacks_factor => Hold::SettingUp,
            Self::Anonymous | Self::EditLink(_) | Self::SiteKey(_) | Self::Token(_) => Hold::None,
        }
    }

    /// The request's sender as the access policy sees it. A session counts as fresh (the
    /// person gave the password, and the second factor if there is one, a few minutes ago)
    /// when it was created or stepped up within `STEP_UP_MS` before `now` (A-05, ADR 0020).
    #[must_use]
    pub fn subject(&self, now: i64) -> Subject<'_> {
        match self {
            Self::Anonymous => Subject::Anonymous,
            Self::EditLink(_) => Subject::EditLink,
            Self::SiteKey(_) => Subject::SiteKey,
            Self::Session(session) => {
                let account = account_of(&session.user);
                if fresh_until(session.created_at, session.stepped_up_at, now).is_some() {
                    Subject::FreshSession(account)
                } else {
                    Subject::Session(account)
                }
            }
            Self::Token(caller) => Subject::Token {
                owner: account_of(&caller.owner),
                scopes: &caller.scopes,
            },
        }
    }
}

/// The cookie that binds a login through the provider to the browser that began it (ADR 0043). It says nothing
/// about a session and is of no use without the answer of the provider.
pub const PROVIDER_COOKIE: HostCookie =
    match HostCookie::new("__Host-stuffcloud-oidc", SameSite::Strict) {
        Some(cookie) => cookie,
        None => unreachable!(),
    };

/// Gives a browser the cookie of a login that began.
pub(crate) fn set_provider_cookie(headers: &mut HeaderMap, browser: &Token) {
    let seconds = u64::try_from(FLOW_TTL_MS / 1000).unwrap_or_default();
    append_cookie(headers, &PROVIDER_COOKIE.set(browser, Some(seconds)));
}

/// Takes the cookie away once the login has ended.
pub(crate) fn clear_provider_cookie(headers: &mut HeaderMap) {
    append_cookie(headers, &PROVIDER_COOKIE.clear());
}

/// The browser of a login that began, if its cookie is there exactly once and well-formed.
pub(crate) fn provider_cookie(headers: &HeaderMap) -> Option<Token> {
    lookup(cookie_values(headers), PROVIDER_COOKIE.name())
        .value()
        .and_then(|value| Token::parse(value).ok())
}

/// A new random token from the operating system.
///
/// # Errors
///
/// An internal problem when the random source fails.
pub fn new_token() -> Result<Token, Problem> {
    let mut bytes = [0_u8; TOKEN_BYTES];
    getrandom::fill(&mut bytes).map_err(|error| Problem::internal(&error))?;
    Ok(Token::from_bytes(bytes))
}

/// Adds a `Set-Cookie` header with this value, if it is a valid header value (it always is
/// for a [`SetCookie`], whose name and value are token characters and hex digits).
fn append_raw(headers: &mut HeaderMap, value: &str) {
    if let Ok(value) = HeaderValue::from_str(value) {
        let _previous = headers.append(SET_COOKIE, value);
    }
}

/// Adds a `Set-Cookie` header. A [`SetCookie`] only comes from `HostCookie::set` and
/// `HostCookie::clear`, so no caller can add a cookie that is not a host-only `__Host-` cookie.
pub(crate) fn append_cookie(headers: &mut HeaderMap, cookie: &SetCookie) {
    append_raw(headers, cookie.as_str());
}

/// The values of a header (all fields of that name), as bytes.
fn values<'a>(headers: &'a HeaderMap, name: &HeaderName) -> Vec<&'a [u8]> {
    headers
        .get_all(name)
        .iter()
        .map(HeaderValue::as_bytes)
        .collect()
}

/// The values of every `Cookie` header field.
fn cookie_values(headers: &HeaderMap) -> Vec<&[u8]> {
    values(headers, &COOKIE)
}

/// The CSRF token in the request's cookie, if it is there exactly once and well-formed.
#[must_use]
pub fn csrf_cookie(headers: &HeaderMap) -> Option<Token> {
    lookup(cookie_values(headers), CSRF_COOKIE.name())
        .value()
        .and_then(|value| Token::parse(value).ok())
}

/// Whether a request may bind a new CSRF token to its session: see
/// [`stuffcloud_core::csrf::may_bind_token`].
#[must_use]
pub fn may_bind_csrf(headers: &HeaderMap) -> bool {
    may_bind_token(&values(headers, &SEC_FETCH_SITE))
}

/// What the `Authorization` header of a request makes of it.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Presented {
    /// No header, or one for another scheme: handled as if there were none.
    Nothing,
    /// A well-formed bearer credential: an API client. `None` when it is no API token secret
    /// (refused like an unknown token).
    Token(Option<ApiSecret>),
    /// The secret of an edit link. `None` when it has not the form of one (refused like an unknown one).
    EditLink(Option<Token>),
    /// The key of a site. `None` as for an edit link.
    SiteKey(Option<Token>),
    /// A broken bearer header or several headers: refused.
    Invalid,
}

/// Reads the `Authorization` header.
fn presented(headers: &HeaderMap) -> Presented {
    match classify(&values(headers, &AUTHORIZATION)) {
        Authorization::Bearer(credential) => Presented::Token(ApiSecret::parse(credential).ok()),
        Authorization::EditLink(secret) => Presented::EditLink(Token::parse(secret).ok()),
        Authorization::SiteKey(secret) => Presented::SiteKey(Token::parse(secret).ok()),
        Authorization::Malformed => Presented::Invalid,
        // Absent, another scheme, or a verdict added later: the cookie and CSRF rules apply.
        _ => Presented::Nothing,
    }
}

/// What the session cookie of a request holds.
#[derive(Debug, Clone, PartialEq, Eq)]
enum SessionCookie {
    /// No session cookie.
    Absent,
    /// Present but malformed or given more than once: cleared, never looked up.
    Invalid,
    /// A well-formed token.
    Token(Token),
}

/// Reads the session cookie.
fn session_cookie(headers: &HeaderMap) -> SessionCookie {
    match lookup(cookie_values(headers), SESSION_COOKIE.name()) {
        Lookup::Absent => SessionCookie::Absent,
        Lookup::Ambiguous => SessionCookie::Invalid,
        Lookup::Found(value) => {
            Token::parse(value).map_or(SessionCookie::Invalid, SessionCookie::Token)
        }
    }
}

/// The CSRF verdict for a request (the part that needs no database).
fn csrf_verdict(parts: &Parts, app: &Origin) -> Result<CsrfPass, CsrfRefusal> {
    let headers = &parts.headers;
    let origins = values(headers, &ORIGIN);
    let fetch_sites = values(headers, &SEC_FETCH_SITE);
    let tokens = values(headers, &HeaderName::from_static(CSRF_HEADER));
    let cookies = cookie_values(headers);
    check(
        &CsrfRequest {
            method: parts.method.as_str(),
            origins: &origins,
            fetch_sites: &fetch_sites,
            tokens: &tokens,
            cookie: lookup(cookies, CSRF_COOKIE.name()),
        },
        app,
    )
}

/// Counts a refusal and logs it, rate limited. The log line names the rule, never a header
/// value or the client.
pub(crate) fn note_rejection(state: &AppState, reason: &'static str, method: &str) {
    state.metrics().record_rejection(reason);
    if let Some(suppressed) = state.rejection_log().admit() {
        tracing::warn!(
            target: "stuffcloud::security",
            reason,
            method,
            suppressed,
            "request refused (logged once per interval; the count is stuffcloud_auth_rejections_total)"
        );
    }
}

/// The answer to a refused state-changing request.
fn refuse(state: &AppState, refusal: CsrfRefusal, method: &str) -> Response {
    note_rejection(state, refusal.code(), method);
    Problem::with_detail(ProblemKind::CsrfRejected, refusal.to_string()).into_response()
}

/// The answer to an `Authorization` header that is no usable bearer token.
fn refuse_authorization(state: &AppState, method: &str) -> Response {
    note_rejection(state, INVALID_AUTHORIZATION, method);
    Problem::with_detail(
        ProblemKind::Unauthenticated,
        "the Authorization header is not exactly one well-formed Bearer token",
    )
    .into_response()
}

/// The answer to a bearer credential that is no live API token: unknown, revoked, rotated
/// away, expired, or not a token secret at all. One answer for all of them, so it tells nothing
/// about which tokens exist.
fn refuse_token(state: &AppState, method: &str) -> Response {
    note_rejection(state, INVALID_TOKEN, method);
    Problem::with_detail(
        ProblemKind::Unauthenticated,
        "the bearer token is not a valid API token (unknown, revoked or expired)",
    )
    .into_response()
}

/// The answer to an edit link that opens nothing: unknown, withdrawn, replaced, of a text that is not online any more, or no secret at all. One
/// answer for all of them, so it says nothing about which texts there are.
fn refuse_edit_link(state: &AppState, method: &str) -> Response {
    note_rejection(state, INVALID_EDIT_LINK, method);
    edit_link_refused().into_response()
}

/// Looks up what an edit link opens. As for the session cookie there is no throttle ([`resolve`]): nobody guesses 256 bits, a wrong secret
/// costs one read by a unique index, and whoever counts them per address holds up the honest ones behind it.
///
/// A site of nobody opens for nobody so far: whose limits count for it is a matter of #54.
async fn resolve_edit_link(
    state: &AppState,
    secret: Option<&Token>,
) -> Result<Option<EditCaller>, Problem> {
    let Some(secret) = secret else {
        return Ok(None);
    };
    let (hash, now) = (token_hash(secret), state.now_millis());
    let open = state.db(move |db| db.find_edit_link(&hash, now)).await?;
    Ok(open.and_then(|open| {
        Some(EditCaller {
            site: open.site,
            owner_id: open.owner_id?,
            token_hash: hash,
        })
    }))
}

/// The caller with this site key, or the answer that refuses it. The network is looked at first, so nobody from elsewhere learns whether a key is
/// one. There is no throttle for the reason that [`resolve_edit_link`] gives.
async fn resolve_site_key(
    state: &AppState,
    parts: &Parts,
    secret: Option<&Token>,
) -> Result<KeyCaller, Problem> {
    let client = admit_stranger(state, parts).await?;
    let caller = match secret.map(token_hash) {
        None => None,
        Some(hash) => state
            .db(move |db| db.find_site_key(&hash))
            .await?
            .map(|site| KeyCaller {
                site,
                token_hash: hash,
                client,
            }),
    };
    caller.ok_or_else(|| {
        note_rejection(state, INVALID_SITE_KEY, parts.method.as_str());
        site_key_refused()
    })
}

/// What the lookup of a bearer token found.
#[derive(Debug)]
enum TokenCheck {
    /// A live token within its pace.
    Accepted(ApiCaller),
    /// No live token has this secret.
    Refused,
    /// A live token beyond its pace: wait this many milliseconds.
    Paced(i64),
    /// No live token, from an address that sent too many of them: wait this many milliseconds.
    Guessing(i64),
}

/// Looks an API token up in the database and logs, rate limited, when its use could not be
/// written down (it is valid all the same, #306).
async fn find_token(state: &AppState, hash: TokenHash, now: i64) -> Result<TokenLookup, Problem> {
    let logger = state.clone();
    state
        .db(move |db| {
            db.find_token_noting(&hash, now, |error| {
                if let Some(suppressed) = logger.token_use_log().admit() {
                    tracing::warn!(
                        target: "stuffcloud::server",
                        %error,
                        suppressed,
                        "the last use of an API token could not be recorded; the token was accepted"
                    );
                }
            })
        })
        .await
}

/// Looks an API token up by the hash of its secret (every request: no cache) and checks its
/// pace. The lookup has a place in the count of the client address `client`; when that has none
/// left, only a token that is one of the live ones is looked up.
async fn resolve_token(
    state: &AppState,
    client: Bucket,
    secret: &ApiSecret,
) -> Result<TokenCheck, Problem> {
    let hash = token_hash(secret.token());
    let now = state.now_millis();
    let place = match state
        .accounts()
        .throttles()
        .reserve_token_lookup(client, now)
    {
        Ok(place) => Some(place),
        Err(wait_ms) => {
            if !state.live_tokens().contain(state, &hash).await? {
                return Ok(TokenCheck::Guessing(wait_ms));
            }
            None
        }
    };
    let found = find_token(state, hash, now).await;
    // Every other outcome is a token that is none: the place counts it when it is dropped.
    if matches!(
        found,
        Ok(TokenLookup::Active(_) | TokenLookup::Waiting(_)) | Err(_)
    ) && let Some(place) = place
    {
        place.refund();
    }
    let (token, awaits_provider) = match found? {
        TokenLookup::Active(token) => (token, false),
        TokenLookup::Waiting(token) => (token, true),
        TokenLookup::Expired | TokenLookup::Unknown => return Ok(TokenCheck::Refused),
    };
    if let Err(wait_ms) = state.token_paces().admit(token.id, now) {
        return Ok(TokenCheck::Paced(wait_ms));
    }
    Ok(TokenCheck::Accepted(ApiCaller {
        owner_lacks_factor: token.owner_lacks_factor,
        awaits_provider,
        owner: token.owner,
        scopes: token.scopes,
        token_id: token.id,
        expires_at: token.expires_at,
        token_hash: hash,
    }))
}

/// Whether a CSRF token is the one bound to a session.
#[must_use]
pub fn bound_to(token: &Token, session: &Session) -> bool {
    constant_time_eq(&token_hash(token)[..], &session.csrf_hash[..])
}

/// Looks the session cookie up. The flag says whether the response must clear the cookie
/// ([`clear_stale_cookie`]): for a malformed or ambiguous cookie and for a session that has
/// expired, never for a valid session or a well-formed token that names no session.
///
/// An expired session is reported once: [`stuffcloud_db::Database::find_session`] deletes it in
/// the same write transaction, so every later request with that token finds no session (or again
/// an expired one, when the write failed). What the lookup could not write is logged, rate limited;
/// the request goes on, because the lookup decides without that write (#348). A token
/// that names no session is what a request still in flight presents after its session was
/// rotated (step-up, confirming or switching off the authenticator app) or replaced by a new
/// login, so it is never cleared: a browser deletes a cookie by name, and the clear would delete
/// the new cookie the browser has stored in the meantime (#308).
///
/// The lookup has no throttle, unlike that of an API token (ADR 0023, addendum #337): for the same
/// reason an unknown session token is nothing suspicious, so counting them would hold back honest
/// browsers. A random cookie costs one read by a unique index and no write, and the same read is
/// free for anybody anyway: with a token (20 per address) or through the public routes that read
/// the settings. A request without a cookie does not get here at all.
async fn resolve(
    state: &AppState,
    cookie: SessionCookie,
) -> Result<(Authentication, bool), Problem> {
    let token = match cookie {
        SessionCookie::Absent => return Ok((Authentication::Anonymous, false)),
        SessionCookie::Invalid => return Ok((Authentication::Anonymous, true)),
        SessionCookie::Token(token) => token,
    };
    let hash = token_hash(&token);
    let timeouts = state.auth().timeouts;
    let now = state.now_millis();
    let logger = state.clone();
    let found = state
        .db(move |db| {
            db.find_session_noting(&hash, &timeouts, now, |error| {
                if let Some(suppressed) = logger.session_write_log().admit() {
                    tracing::warn!(
                        target: "stuffcloud::server",
                        %error,
                        suppressed,
                        "the lookup of a session could not write (its last use, its end or the withdrawal of a login from the future); the request was decided without it"
                    );
                }
            })
        })
        .await?;
    Ok(match found {
        SessionLookup::Active(session) => (Authentication::Session(session), false),
        SessionLookup::Expired(_) => (Authentication::Anonymous, true),
        SessionLookup::Unknown => (Authentication::Anonymous, false),
    })
}

/// Whether the response headers set (or clear) `cookie`: a `Set-Cookie` whose name is exactly
/// the cookie's name.
fn sets_cookie(headers: &HeaderMap, cookie: &HostCookie) -> bool {
    let name = cookie.name().as_bytes();
    headers.get_all(SET_COOKIE).iter().any(|value| {
        value
            .as_bytes()
            .strip_prefix(name)
            .is_some_and(|rest| rest.first() == Some(&b'='))
    })
}

/// Clears the session cookie in a response when `clear` says so ([`resolve`]) and the response
/// does not set the session cookie itself: a login, a registration, the second login step and a
/// rotation set the new cookie, and a browser applies `Set-Cookie` headers in order, so a clear
/// after it would delete the session the response just started (#308).
fn clear_stale_cookie(headers: &mut HeaderMap, clear: bool) {
    if clear && !sets_cookie(headers, &SESSION_COOKIE) {
        append_cookie(headers, &SESSION_COOKIE.clear());
    }
}

/// The middleware: see the module documentation.
pub async fn authenticate(State(state): State<AppState>, request: Request, next: Next) -> Response {
    let (mut parts, body) = request.into_parts();
    match presented(&parts.headers) {
        Presented::Token(None) => return refuse_token(&state, parts.method.as_str()),
        Presented::Token(Some(secret)) => {
            let client = client_of(&state, &parts).bucket;
            let caller = match resolve_token(&state, client, &secret).await {
                Ok(TokenCheck::Accepted(caller)) => caller,
                Ok(TokenCheck::Refused) => return refuse_token(&state, parts.method.as_str()),
                Ok(TokenCheck::Paced(wait_ms)) => {
                    note_rejection(&state, TOKEN_RATE, parts.method.as_str());
                    return Problem::token_rate(wait_ms).into_response();
                }
                Ok(TokenCheck::Guessing(wait_ms)) => {
                    note_rejection(&state, TOKEN_GUESSES, parts.method.as_str());
                    return Problem::token_guesses(wait_ms).into_response();
                }
                Err(problem) => return problem.into_response(),
            };
            let _previous = parts.extensions.insert(Authentication::Token(caller));
            return next.run(Request::from_parts(parts, body)).await;
        }
        Presented::EditLink(secret) => {
            // Only a Bearer token is free of this check, whoever sends it.
            if let Err(refusal) = csrf_verdict(&parts, &state.auth().app_origin) {
                return refuse(&state, refusal, parts.method.as_str());
            }
            let caller = match resolve_edit_link(&state, secret.as_ref()).await {
                Ok(Some(caller)) => caller,
                Ok(None) => return refuse_edit_link(&state, parts.method.as_str()),
                Err(problem) => return problem.into_response(),
            };
            let _previous = parts.extensions.insert(Authentication::EditLink(caller));
            return next.run(Request::from_parts(parts, body)).await;
        }
        Presented::SiteKey(secret) => {
            // As for an edit link: whoever can send the key from a browser has to come from a page of the app.
            if let Err(refusal) = csrf_verdict(&parts, &state.auth().app_origin) {
                return refuse(&state, refusal, parts.method.as_str());
            }
            let caller = match resolve_site_key(&state, &parts, secret.as_ref()).await {
                Ok(caller) => caller,
                Err(problem) => return problem.into_response(),
            };
            let _previous = parts.extensions.insert(Authentication::SiteKey(caller));
            return next.run(Request::from_parts(parts, body)).await;
        }
        Presented::Invalid => return refuse_authorization(&state, parts.method.as_str()),
        Presented::Nothing => {}
    }
    let verified = match csrf_verdict(&parts, &state.auth().app_origin) {
        Ok(CsrfPass::SafeMethod) => None,
        Ok(CsrfPass::Verified(token)) => Some(token),
        Err(refusal) => return refuse(&state, refusal, parts.method.as_str()),
    };
    let (authentication, clear) = match resolve(&state, session_cookie(&parts.headers)).await {
        Ok(resolved) => resolved,
        Err(problem) => return problem.into_response(),
    };
    if let (Some(token), Authentication::Session(session)) = (&verified, &authentication)
        && !bound_to(token, session)
    {
        return refuse(&state, CsrfRefusal::TokenMismatch, parts.method.as_str());
    }
    let _previous = parts.extensions.insert(authentication);
    let mut response = next.run(Request::<Body>::from_parts(parts, body)).await;
    clear_stale_cookie(response.headers_mut(), clear);
    response
}

/// Fresh session and CSRF tokens for a new or rotated session.
#[derive(Debug)]
pub struct IssuedTokens {
    /// The session token (goes only into the cookie).
    pub session: Token,
    /// The CSRF token (cookie and response body).
    pub csrf: Token,
}

impl IssuedTokens {
    /// Two new random tokens.
    ///
    /// # Errors
    ///
    /// An internal problem when the random source fails.
    pub fn generate() -> Result<Self, Problem> {
        Ok(Self {
            session: new_token()?,
            csrf: new_token()?,
        })
    }

    /// Sets both cookies on a response; the session cookie lives until the absolute
    /// timeout of the session.
    pub fn set_cookies(&self, headers: &mut HeaderMap, max_age: u64) {
        append_cookie(headers, &SESSION_COOKIE.set(&self.session, Some(max_age)));
        append_cookie(headers, &CSRF_COOKIE.set(&self.csrf, None));
    }

    /// What the database stores to give an existing session these tokens: their hashes.
    #[must_use]
    pub fn rotation(&self) -> Rotation {
        Rotation {
            token_hash: token_hash(&self.session),
            csrf_hash: token_hash(&self.csrf),
        }
    }
}

/// Sets the cookies of a session that was just given `tokens` (a rotation after a change of its
/// privilege, A-05) on `response`: the session cookie lives until the absolute timeout of the
/// session, which still counts from its login. The one place besides the login that sets the
/// cookies of a session; they are built here, like every other cookie of the app.
pub(crate) fn set_rotated_cookies(
    state: &AppState,
    response: &mut Response,
    session: &Session,
    tokens: &IssuedTokens,
) {
    let max_age = state
        .auth()
        .timeouts
        .remaining_secs(session.created_at, state.now_millis());
    tokens.set_cookies(response.headers_mut(), max_age);
}

/// Starts a session for an account that has just proved who it is (the login flows of
/// A-03 to A-06 call this). The session the request presented, if any, is ended: a login
/// never keeps a session id that existed before it (session fixation).
///
/// # Errors
///
/// An internal problem when the random source or the database fails (also for an unknown
/// account); forbidden (and audited) for a service account, which has no interactive login; the
/// answer to a failed login for a disabled account.
pub async fn start_session(
    state: &AppState,
    parts: &Parts,
    user_id: i64,
) -> Result<(Session, IssuedTokens), Problem> {
    let tokens = IssuedTokens::generate()?;
    let new = new_session(state, parts, user_id, &tokens);
    let timeouts = state.auth().timeouts;
    let now = state.now_millis();
    let created = state
        .db_outcome(move |db| db.create_session(&new, &timeouts, now))
        .await?;
    match created {
        Ok(session) => Ok((session, tokens)),
        Err(DbError::NoInteractiveLogin(id)) => {
            refuse_service_login(state, id).await;
            Err(Problem::with_detail(
                ProblemKind::Forbidden,
                "service accounts have no interactive login; use an API token",
            ))
        }
        Err(error) => Err(Problem::database(&error)),
    }
}

/// What the database stores for a new session of `user_id` with `tokens`: their hashes, the
/// session the request presented (it ends: no fixation) and the cap of the deployment.
pub(crate) fn new_session(
    state: &AppState,
    parts: &Parts,
    user_id: i64,
    tokens: &IssuedTokens,
) -> NewSession {
    NewSession {
        user_id,
        token_hash: token_hash(&tokens.session),
        csrf_hash: token_hash(&tokens.csrf),
        replaces: Authentication::of(parts)
            .session()
            .map(|session| PresentedSession {
                id: session.id,
                token_hash: session.token_hash,
            }),
        max_per_user: Some(state.auth().max_sessions),
    }
}

/// Counts and audits a login that was refused because the account is a service account.
async fn refuse_service_login(state: &AppState, user_id: i64) {
    state.metrics().record_rejection(SERVICE_LOGIN);
    let who = actor(user_id);
    let now = state.now_millis();
    let _audited = state
        .db(move |db| {
            db.record_security_event(
                Some(&who),
                LOGIN_REFUSED,
                USER_KIND,
                &user_id.to_string(),
                now,
            )
        })
        .await;
}

/// The answer to an edit link that opens no text, before the request or while it ran.
pub(crate) fn edit_link_refused() -> Problem {
    Problem::with_detail(
        ProblemKind::Unauthenticated,
        "this edit link opens no text: it is incomplete, was withdrawn or replaced, or its text is not online",
    )
}

/// The answer to a key that opens no site, before the request or while it ran. One for all of them, so it says nothing about which sites there are.
pub(crate) fn site_key_refused() -> Problem {
    Problem::with_detail(
        ProblemKind::Unauthenticated,
        "this key opens no site: it is incomplete, or its site was deleted, by its key, by an admin or because its time was over",
    )
}

/// The answer to a request whose session ended while it was being handled (a logout in
/// parallel): nothing was changed. The one text of this case.
pub(crate) fn session_ended() -> Problem {
    Problem::with_detail(ProblemKind::Unauthenticated, "the session has ended")
}

/// The answer to a request whose API token lost its secret while the request ran: nothing was
/// changed. The one text of this case.
pub(crate) fn token_ended() -> Problem {
    Problem::with_detail(
        ProblemKind::Unauthenticated,
        "the API token of this request was revoked, rotated or has expired while it ran",
    )
}

/// The answer to a request whose API token lost a permission while the request ran (#334): nothing
/// was changed. Sent again, the request is judged by what the token may do now.
pub(crate) fn token_reduced() -> Problem {
    Problem::with_detail(
        ProblemKind::Forbidden,
        "the API token of this request lost permissions while it ran (its scopes were narrowed or the role of its account was lowered); nothing was changed",
    )
}

#[cfg(test)]
mod tests {
    use axum::http::Request as HttpRequest;

    use super::*;

    fn parts(headers: &[(&str, &str)]) -> Parts {
        let mut builder = HttpRequest::builder().method("PUT").uri("/x");
        for (name, value) in headers {
            builder = builder.header(*name, *value);
        }
        builder.body(()).unwrap().into_parts().0
    }

    #[test]
    fn cookie_definitions() {
        assert_eq!(SESSION_COOKIE.name(), "__Host-stuffcloud-session");
        assert_eq!(SESSION_COOKIE.same_site(), SameSite::Lax);
        assert_eq!(CSRF_COOKIE.name(), "__Host-stuffcloud-csrf");
        assert_eq!(CSRF_COOKIE.same_site(), SameSite::Strict);
        assert_eq!(PROVIDER_COOKIE.name(), "__Host-stuffcloud-oidc");
        assert_eq!(PROVIDER_COOKIE.same_site(), SameSite::Strict);
    }

    #[test]
    fn tokens_are_random() {
        let a = new_token().unwrap();
        let b = new_token().unwrap();
        assert_ne!(a, b);
        assert_ne!(a.as_bytes(), &[0; TOKEN_BYTES]);
        let issued = IssuedTokens::generate().unwrap();
        assert_ne!(issued.session, issued.csrf);
    }

    #[test]
    fn a_rotation_holds_the_hashes_of_both_tokens() {
        let issued = IssuedTokens::generate().unwrap();
        let rotation = issued.rotation();
        assert_eq!(rotation.token_hash, token_hash(&issued.session));
        assert_eq!(rotation.csrf_hash, token_hash(&issued.csrf));
        assert_ne!(rotation.token_hash, rotation.csrf_hash);
    }

    #[test]
    fn session_cookie_states() {
        let token = Token::from_bytes([3; 32]);
        let hex = token.to_hex();
        let cookie = |value: &str| parts(&[("cookie", value)]).headers;
        assert_eq!(session_cookie(&HeaderMap::new()), SessionCookie::Absent);
        assert_eq!(
            session_cookie(&cookie(&format!("__Host-stuffcloud-session={hex}"))),
            SessionCookie::Token(token.clone())
        );
        assert_eq!(
            session_cookie(&cookie("__Host-stuffcloud-session=nope")),
            SessionCookie::Invalid
        );
        assert_eq!(
            session_cookie(&cookie(&format!(
                "__Host-stuffcloud-session={hex}; __Host-stuffcloud-session={hex}"
            ))),
            SessionCookie::Invalid
        );
        assert_eq!(
            session_cookie(&cookie(&format!("stuffcloud-session={hex}"))),
            SessionCookie::Absent
        );
        assert_eq!(
            csrf_cookie(&cookie(&format!("__Host-stuffcloud-csrf={hex}"))),
            Some(token)
        );
        assert_eq!(csrf_cookie(&cookie("__Host-stuffcloud-csrf=x")), None);
        assert_eq!(csrf_cookie(&HeaderMap::new()), None);
    }

    #[test]
    fn appended_cookies() {
        let mut headers = HeaderMap::new();
        append_raw(&mut headers, "a=1");
        append_raw(&mut headers, "b=2");
        append_raw(&mut headers, "bad\nvalue");
        let all: Vec<&str> = headers
            .get_all(SET_COOKIE)
            .iter()
            .map(|value| value.to_str().unwrap())
            .collect();
        assert_eq!(all, ["a=1", "b=2"]);
        let issued = IssuedTokens::generate().unwrap();
        let mut headers = HeaderMap::new();
        issued.set_cookies(&mut headers, 42);
        let all: Vec<String> = headers
            .get_all(SET_COOKIE)
            .iter()
            .map(|value| value.to_str().unwrap().to_owned())
            .collect();
        assert_eq!(
            all,
            [
                SESSION_COOKIE.set(&issued.session, Some(42)).to_string(),
                CSRF_COOKIE.set(&issued.csrf, None).to_string()
            ]
        );
        let mut headers = HeaderMap::new();
        append_cookie(&mut headers, &SESSION_COOKIE.clear());
        assert_eq!(
            headers.get(SET_COOKIE).unwrap().to_str().unwrap(),
            SESSION_COOKIE.clear().as_str()
        );
    }

    /// Every `Set-Cookie` value of `headers`, in order.
    fn set_cookie_values(headers: &HeaderMap) -> Vec<String> {
        headers
            .get_all(SET_COOKIE)
            .iter()
            .map(|value| value.to_str().unwrap().to_owned())
            .collect()
    }

    #[test]
    fn a_set_cookie_is_found_by_its_exact_name() {
        let with = |values: &[&str]| {
            let mut headers = HeaderMap::new();
            for value in values {
                append_raw(&mut headers, value);
            }
            headers
        };
        let session = SESSION_COOKIE.set(&Token::from_bytes([4; 32]), Some(60));
        let csrf = CSRF_COOKIE.set(&Token::from_bytes([5; 32]), None);
        assert!(!sets_cookie(&HeaderMap::new(), &SESSION_COOKIE));
        assert!(sets_cookie(&with(&[session.as_str()]), &SESSION_COOKIE));
        assert!(!sets_cookie(&with(&[session.as_str()]), &CSRF_COOKIE));
        assert!(sets_cookie(&with(&[csrf.as_str()]), &CSRF_COOKIE));
        assert!(!sets_cookie(&with(&[csrf.as_str()]), &SESSION_COOKIE));
        // A clear sets the cookie too (to nothing).
        assert!(sets_cookie(
            &with(&[SESSION_COOKIE.clear().as_str()]),
            &SESSION_COOKIE
        ));
        // Found in any position, not only the first.
        assert!(sets_cookie(
            &with(&[csrf.as_str(), session.as_str()]),
            &SESSION_COOKIE
        ));
        // Only the exact name counts: a longer name, a shorter one, a name in another case and
        // the name without its `=` are other cookies.
        for other in [
            "__Host-stuffcloud-sessionx=1; Path=/",
            "__Host-stuffcloud-sessio=1; Path=/",
            "__host-stuffcloud-session=1; Path=/",
            "__Host-stuffcloud-session",
            "x__Host-stuffcloud-session=1",
            "stuffcloud-session=1",
        ] {
            assert!(!sets_cookie(&with(&[other]), &SESSION_COOKIE), "{other}");
        }
    }

    #[test]
    fn a_stale_cookie_is_cleared_only_when_nothing_replaces_it() {
        let clear = SESSION_COOKIE.clear().to_string();
        let session = SESSION_COOKIE
            .set(&Token::from_bytes([6; 32]), Some(60))
            .to_string();
        let csrf = CSRF_COOKIE
            .set(&Token::from_bytes([7; 32]), None)
            .to_string();
        // Nothing to clear: the response is left as it is.
        let mut headers = HeaderMap::new();
        clear_stale_cookie(&mut headers, false);
        assert!(set_cookie_values(&headers).is_empty(), "no cookie is set");
        // A stale cookie and a response that sets none: cleared.
        let mut headers = HeaderMap::new();
        clear_stale_cookie(&mut headers, true);
        assert_eq!(set_cookie_values(&headers), std::slice::from_ref(&clear));
        // A response that sets only the CSRF cookie still clears the session cookie after it.
        let mut headers = HeaderMap::new();
        append_raw(&mut headers, &csrf);
        clear_stale_cookie(&mut headers, true);
        assert_eq!(set_cookie_values(&headers), [csrf.clone(), clear.clone()]);
        // A response that sets the session cookie (a login, a rotation) keeps it as the last word.
        for wanted in [true, false] {
            let mut headers = HeaderMap::new();
            append_raw(&mut headers, &session);
            append_raw(&mut headers, &csrf);
            clear_stale_cookie(&mut headers, wanted);
            assert_eq!(
                set_cookie_values(&headers),
                [session.clone(), csrf.clone()],
                "{wanted}"
            );
        }
        // A response that clears the cookie itself (a logout) gets no second clear.
        let mut headers = HeaderMap::new();
        append_raw(&mut headers, &clear);
        clear_stale_cookie(&mut headers, true);
        assert_eq!(set_cookie_values(&headers), [clear]);
    }

    #[test]
    fn the_authorization_header_decides_how_a_request_is_read() {
        let of = |values: &[&str]| {
            let mut headers = HeaderMap::new();
            for value in values {
                let _ = headers.append(AUTHORIZATION, HeaderValue::from_str(value).unwrap());
            }
            presented(&headers)
        };
        assert_eq!(of(&[]), Presented::Nothing);
        assert_eq!(of(&["Bearer abc"]), Presented::Token(None));
        assert_eq!(of(&["bearer abc=="]), Presented::Token(None));
        let secret = stuffcloud_core::api_token::secret_from([7; 32]);
        let text = secret.expose();
        assert_eq!(
            of(&[&format!("Bearer {text}")]),
            Presented::Token(Some(secret.clone()))
        );
        assert_eq!(
            of(&[&format!("bEaReR {text}")]),
            Presented::Token(Some(secret))
        );
        // The hex of a session token is no API token secret.
        let hex = Token::from_bytes([7; 32]).to_hex();
        assert_eq!(of(&[&format!("Bearer {hex}")]), Presented::Token(None));
        for other in ["Basic dXNlcjpwYXNz", "Digest a=b", "Negotiate x", "NTLM x"] {
            assert_eq!(of(&[other]), Presented::Nothing, "{other}");
        }
        for broken in ["Bearer", "Bearer a=b", "Bearer a b"] {
            assert_eq!(of(&[broken]), Presented::Invalid, "{broken}");
        }
        assert_eq!(of(&["Bearer abc", "Bearer abc"]), Presented::Invalid);
        assert_eq!(of(&["Basic x", "Bearer abc"]), Presented::Invalid);
    }

    #[test]
    fn binding_a_token_needs_a_same_origin_or_user_request() {
        let headers = |sites: &[&str]| {
            let mut headers = HeaderMap::new();
            for site in sites {
                let _ = headers.append(SEC_FETCH_SITE, HeaderValue::from_str(site).unwrap());
            }
            headers
        };
        assert!(may_bind_csrf(&headers(&[])));
        assert!(may_bind_csrf(&headers(&["same-origin"])));
        assert!(may_bind_csrf(&headers(&["none"])));
        assert!(!may_bind_csrf(&headers(&["cross-site"])));
        assert!(!may_bind_csrf(&headers(&["same-site"])));
        assert!(!may_bind_csrf(&headers(&["same-origin", "same-origin"])));
    }

    #[test]
    fn verdicts_read_every_header() {
        let app = Origin::parse(b"https://app.example.com").unwrap();
        let hex = Token::from_bytes([5; 32]).to_hex();
        let cookie = format!("__Host-stuffcloud-csrf={hex}");
        let good = parts(&[
            ("origin", "https://app.example.com"),
            ("sec-fetch-site", "same-origin"),
            ("x-csrf-token", &hex),
            ("cookie", &cookie),
        ]);
        assert!(matches!(
            csrf_verdict(&good, &app),
            Ok(CsrfPass::Verified(_))
        ));
        let cross = parts(&[
            ("origin", "https://app.example.com"),
            ("sec-fetch-site", "same-site"),
            ("x-csrf-token", &hex),
            ("cookie", &cookie),
        ]);
        assert_eq!(
            csrf_verdict(&cross, &app),
            Err(CsrfRefusal::CrossSiteRequest)
        );
        let no_cookie = parts(&[
            ("origin", "https://app.example.com"),
            ("x-csrf-token", &hex),
        ]);
        assert_eq!(
            csrf_verdict(&no_cookie, &app),
            Err(CsrfRefusal::MissingToken)
        );
    }

    #[test]
    fn the_audit_actor_names_the_credential() {
        let user = User {
            id: 3,
            login: "alice".to_owned(),
            kind: stuffcloud_core::session::UserKind::Person,
            role: stuffcloud_core::session::Role::User,
            created_at: 0,
        };
        assert_eq!(Authentication::Anonymous.actor(), None);
        let session = Authentication::Session(Session {
            id: 8,
            user: user.clone(),
            token_hash: [0; 32].into(),
            csrf_hash: [0; 32].into(),
            created_at: 0,
            last_seen_at: 0,
            stepped_up_at: None,
            hold: Hold::None,
        });
        // The session's id is not part of it: the account and the kind of credential are.
        assert_eq!(session.actor().as_deref(), Some("user:3/session"));
        let token = Authentication::Token(ApiCaller {
            owner: user,
            scopes: Scopes::none(),
            token_id: 8,
            expires_at: None,
            token_hash: [0; 32].into(),
            owner_lacks_factor: false,
            awaits_provider: false,
        });
        assert_eq!(token.actor().as_deref(), Some("user:3/token:8"));
    }

    /// #334: the store compares what a token may do in the write with what it could do here, so the
    /// scopes beyond the role of its account are no part of it.
    #[test]
    fn a_token_is_handed_to_the_store_with_what_it_may_do() {
        use stuffcloud_core::session::{Role, UserKind};

        let timeouts = Timeouts {
            idle_ms: 1,
            absolute_ms: 2,
        };
        let owner = User {
            id: 3,
            login: "ci".to_owned(),
            kind: UserKind::Service,
            role: Role::User,
            created_at: 0,
        };
        let token = Authentication::Token(ApiCaller {
            owner,
            scopes: Scopes::parse(["sites:write", "admin:users:write"]).unwrap(),
            token_id: 8,
            expires_at: None,
            token_hash: [7; 32].into(),
            owner_lacks_factor: false,
            awaits_provider: false,
        });
        assert_eq!(
            token.credential(&timeouts),
            Some(Credential::Token {
                lacked_factor: false,
                token: ActingToken {
                    id: 8,
                    hash: [7; 32].into()
                },
                permissions: Scopes::parse(["sites:read", "sites:write"]).unwrap(),
            })
        );
        assert_eq!(Authentication::Anonymous.credential(&timeouts), None);
    }

    #[test]
    fn authentication_of_parts() {
        let mut request = parts(&[]);
        assert_eq!(Authentication::of(&request), Authentication::Anonymous);
        assert_eq!(Authentication::Anonymous.session(), None);
        let _previous = request.extensions.insert(Authentication::Anonymous);
        assert_eq!(Authentication::of(&request), Authentication::Anonymous);
    }
}
