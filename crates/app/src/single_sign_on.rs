//! Single sign-on (A-06, ADR 0043): what the app knows about the provider, the logins that are open, and
//! the exchange of an answer for a person.
//!
//! - The settings are read for every request, so a change counts at once; a login that began before it is
//!   refused.
//! - The discovery document and the keys are kept for [`KNOWN_FOR_MS`]. One request at a time asks for
//!   them, and a failure is remembered for [`FAILED_FOR_MS`]: however many strangers begin a login, the
//!   provider is asked four times a minute at most.
//! - A token signed with a key we do not have makes us read the keys again, at most once per
//!   [`KEYS_EVERY_MS`].
//! - An open login is in memory ([`Flows`]), found by the hash of its `state`, and works once.
//! - The client secret is opened only for the exchange. Why something failed is one of our own words, in
//!   the log only.
//! - Only `invalid_grant` and `invalid_request` of the token endpoint are about the code a browser brought.
//!   Every other refusal is about us, a client secret that was changed at the provider above all: nobody
//!   guessed anything, and the operator has to act (#448).

use std::fmt;
use std::sync::Arc;

use stuffcloud_core::account::Email;
use stuffcloud_core::client_ip::Bucket;
use stuffcloud_core::oidc::{Oidc, ProviderUrl, redirect_uri, shown_name};
use stuffcloud_core::oidc_login::{FLOW_TTL_MS, MAX_NAME_TRIES, ProviderAnswer};
use stuffcloud_core::secret::{Secret, SecretField};
use stuffcloud_core::session::{MINUTE_MS, Role};
use stuffcloud_core::token::Token;
use stuffcloud_db::{LinkedIdentity, StoredSecret, TokenHash, token_hash};
use stuffcloud_oidc::{
    Authorization, DiscoveryError, Exchange, Expected, KeySet, Provider, Refusal,
    authorization_url, id_token, token_error, token_request, verify,
};
use tokio::sync::Mutex;

use crate::auth::new_token;
use crate::ceremonies::{LOGIN_SHARES, SESSION_SHARES, Starter};
use crate::config::{Environment, ProcessEnvironment};
use crate::mail::{SecretError, resolve_secret};
use crate::open_table::{Entry, Table};
use crate::problem::{Problem, ProblemKind};
use crate::provider_client::{CallError, ProviderClient};
use crate::sampler::LogSampler;
use crate::secrets::{Unavailable, Vault};
use crate::settings::KIND;
use crate::state::{AppState, REJECTION_LOG_INTERVAL};

/// How long the discovery document and the keys are used before they are read again.
pub const KNOWN_FOR_MS: i64 = 60 * MINUTE_MS;

/// How long a failure to read them is remembered.
pub const FAILED_FOR_MS: i64 = 15_000;

/// How often the keys are read again for a token whose key is not among them.
pub const KEYS_EVERY_MS: i64 = MINUTE_MS;

/// Most bytes of a discovery document and of the answer to a code.
const MAX_ANSWER: usize = 64 * 1024;

/// Most bytes of a key set.
const MAX_KEY_SET: usize = 256 * 1024;

/// Most open logins in each table.
const CAPACITY: usize = 4096;

/// Whether `now` is less than `span` after `then`; not when the clock was set back.
fn within(then: i64, now: i64, span: i64) -> bool {
    (0..span).contains(&now.saturating_sub(then))
}

/// The settings group `oidc` as it is now.
#[derive(Debug)]
pub struct Setup {
    /// The settings.
    pub oidc: Oidc,
    /// Their entity tag.
    pub etag: String,
    /// The issuer.
    pub issuer: ProviderUrl,
    stored: Option<StoredSecret>,
}

/// The settings group `oidc`, `None` when it was never written (or was deleted).
///
/// # Errors
///
/// An internal problem when the database fails or holds a broken document.
pub async fn setup(state: &AppState) -> Result<Option<Setup>, Problem> {
    let read = state
        .db(|db| db.get_with_secrets(KIND, Oidc::GROUP))
        .await?;
    read.map(|(settings, secrets)| {
        let oidc: Oidc =
            serde_json::from_str(&settings.body).map_err(|error| Problem::internal(&error))?;
        Ok(Setup {
            issuer: oidc
                .issuer_url()
                .map_err(|error| Problem::internal(&error))?,
            oidc,
            etag: settings.etag,
            stored: secrets.into_iter().next(),
        })
    })
    .transpose()
}

/// The answer when single sign-on is off.
pub(crate) fn not_configured() -> Problem {
    Problem::with_detail(
        ProblemKind::OidcNotConfigured,
        "this instance has no single sign-on",
    )
}

/// [`setup`], or the answer when there is none.
pub(crate) async fn required_setup(state: &AppState) -> Result<Setup, Problem> {
    setup(state).await?.ok_or_else(not_configured)
}

impl Setup {
    /// The stored client secret, opened. Settings that name one while there is none (a damaged
    /// database) are treated like one that does not decrypt.
    fn stored_secret(&self, vault: &Vault) -> Result<Secret, Unavailable> {
        vault.open(self.stored.as_ref().ok_or(Unavailable::CannotDecrypt)?)
    }

    /// Why nobody can log in through the provider until an operator acts: the client secret is stored
    /// and cannot be opened.
    #[must_use]
    pub fn blocked(&self, vault: &Vault) -> Option<Unavailable> {
        matches!(self.oidc.client_secret, Some(SecretField::Stored))
            .then(|| self.stored_secret(vault).err())
            .flatten()
    }

    fn client_secret(
        &self,
        vault: &Vault,
        env: &dyn Environment,
    ) -> Result<Option<Secret>, SecretTrouble> {
        match &self.oidc.client_secret {
            None => Ok(None),
            Some(SecretField::Ref(reference)) => {
                let resolved = resolve_secret(env, reference).map_err(SecretTrouble::Reference)?;
                Ok(Some(Secret::new(resolved.expose().to_owned())))
            }
            // A value is stored before the settings are; this is what is left in the document.
            Some(SecretField::Stored | SecretField::Value(_)) => self
                .stored_secret(vault)
                .map(Some)
                .map_err(SecretTrouble::Stored),
        }
    }
}

/// Why there is no client secret. The text names a variable at most, never a value.
#[derive(Debug, Clone, PartialEq, Eq)]
enum SecretTrouble {
    /// The reference gives none.
    Reference(SecretError),
    /// The stored one cannot be used.
    Stored(Unavailable),
}

impl fmt::Display for SecretTrouble {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Reference(error) => error.fmt(f),
            Self::Stored(reason) => {
                write!(f, "the stored client secret is unavailable: {reason}")
            }
        }
    }
}

/// Why the provider cannot be used now. The text is for the operator and holds nothing the provider said.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Trouble {
    /// No usable answer.
    Call(CallError),
    /// Its discovery document cannot be used.
    Discovery(DiscoveryError),
    /// Its keys are no key set, or none of them can be used.
    Keys,
}

impl fmt::Display for Trouble {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Call(error) => error.fmt(f),
            Self::Discovery(error) => error.fmt(f),
            Self::Keys => f.write_str("the key set of the provider has no key that can be used"),
        }
    }
}

impl std::error::Error for Trouble {}

impl From<CallError> for Trouble {
    fn from(error: CallError) -> Self {
        Self::Call(error)
    }
}

/// The provider as it described itself.
#[derive(Clone)]
struct Known {
    provider: Arc<Provider>,
    keys: Arc<KeySet>,
    read_at: i64,
    keys_asked_at: i64,
}

/// What the last question gave.
enum Last {
    Known(Known),
    Failed {
        issuer: ProviderUrl,
        at: i64,
        trouble: Trouble,
    },
}

/// A login that began.
#[derive(Debug)]
pub struct Flow {
    nonce: Token,
    verifier: Token,
    started_at: i64,
    etag: String,
}

/// What a session began.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InSession {
    /// Linking an account of the provider.
    Link,
    /// A step-up.
    StepUp,
}

/// Who logged in to the provider.
#[derive(Clone, PartialEq, Eq)]
pub struct Person {
    /// Their fixed id with the issuer.
    pub subject: String,
    /// The role their groups give, if groups are mapped.
    pub role: Option<Role>,
    /// When they last proved who they are, there.
    pub proven_at: Option<i64>,
    /// What the provider calls them.
    pub username: Option<String>,
    /// Their address, if the provider checked it.
    pub email: Option<Email>,
}

impl Person {
    /// What to call them once in an answer to themselves: their name there, or else their address.
    #[must_use]
    pub fn shown(&self) -> Option<String> {
        self.username.as_deref().and_then(shown_name).or_else(|| {
            self.email
                .as_ref()
                .and_then(|email| shown_name(email.as_str()))
        })
    }
}

/// Leaves the person out.
impl fmt::Debug for Person {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Person").finish_non_exhaustive()
    }
}

/// A person without an account here who has to choose a login name.
#[derive(Debug)]
pub struct Pending {
    /// Who it is.
    pub person: Person,
    /// The browser that logged in.
    pub browser: TokenHash,
    /// The settings they logged in with.
    pub etag: String,
    /// How many names they may still try.
    pub tries: u32,
}

/// The open logins. Those of strangers and those of sessions are apart, as with passkeys.
#[derive(Debug)]
pub struct Flows {
    logins: Table<Bucket, (TokenHash, Flow)>,
    sessions: Table<Starter, (InSession, Flow)>,
    names: Table<Bucket, Pending>,
}

impl Flows {
    /// Tables of at most `capacity` entries each.
    #[must_use]
    pub const fn with_capacity(capacity: usize) -> Self {
        Self {
            logins: Table::new(LOGIN_SHARES, capacity, FLOW_TTL_MS),
            sessions: Table::new(SESSION_SHARES, capacity, FLOW_TTL_MS),
            names: Table::new(LOGIN_SHARES, capacity, FLOW_TTL_MS),
        }
    }

    /// Opens a login of the browser with the cookie `browser`.
    pub fn open_login(&self, begun: Begun, browser: &Token, client: Bucket) {
        let entry = Entry {
            token: token_hash(&begun.state),
            owner: client,
            opened_at: begun.flow.started_at,
            value: (token_hash(browser), begun.flow),
        };
        self.logins.open(entry, |_client| false);
    }

    /// Takes the login `state` out. It is gone then, also when it was opened by another browser: `None`.
    pub fn take_login(&self, state: &Token, browser: Option<&Token>, now: i64) -> Option<Flow> {
        let entry = self.logins.take(&token_hash(state), now)?;
        let (expected, flow) = entry.value;
        (Some(expected) == browser.map(token_hash)).then_some(flow)
    }

    /// Opens a link or a step-up of a session. `live` are the sessions of the account that exist.
    pub fn open_in_session(&self, begun: Begun, kind: InSession, starter: Starter, live: &[i64]) {
        let entry = Entry {
            token: token_hash(&begun.state),
            owner: starter,
            opened_at: begun.flow.started_at,
            value: (kind, begun.flow),
        };
        self.sessions.open(entry, |owner| {
            owner.user_id == starter.user_id && !live.contains(&owner.session_id)
        });
    }

    /// Takes a link or a step-up out; `None` when it was opened by another session or for something else.
    pub fn take_in_session(
        &self,
        state: &Token,
        kind: InSession,
        starter: Starter,
        now: i64,
    ) -> Option<Flow> {
        let entry = self.sessions.take(&token_hash(state), now)?;
        let (expected, flow) = entry.value;
        (expected == kind && entry.owner == starter).then_some(flow)
    }

    /// Keeps a person who has to choose a name, under `ticket`.
    pub fn open_name(&self, ticket: &Token, pending: Pending, client: Bucket, now: i64) {
        let entry = Entry {
            token: token_hash(ticket),
            owner: client,
            opened_at: now,
            value: pending,
        };
        self.names.open(entry, |_client| false);
    }

    /// Takes the person out for one try with a name; `None` for another browser. [`Flows::put_name_back`]
    /// puts them back.
    pub fn take_name(&self, ticket: &Token, browser: Option<&Token>, now: i64) -> Option<NameTry> {
        let entry = self.names.take(&token_hash(ticket), now)?;
        (Some(entry.value.browser) == browser.map(token_hash)).then_some(NameTry(entry))
    }

    /// Puts a person back whose name was taken, unless that was the last try.
    pub fn put_name_back(&self, tried: NameTry) {
        let NameTry(mut entry) = tried;
        entry.value.tries = entry.value.tries.saturating_sub(1);
        if entry.value.tries > 0 {
            self.names.put_back(entry);
        }
    }

    /// Forgets what an account that is deleted began, and the persons with one of its `identities` who still
    /// had to choose a name: whoever comes back logs in to the provider again. The issuer of a waiting person
    /// is not known here; somebody else with the same subject only has to log in again too.
    pub fn forget_account(&self, user_id: i64, identities: &[LinkedIdentity]) {
        self.sessions.forget(|entry| entry.owner.user_id == user_id);
        self.names.forget(|entry| {
            identities
                .iter()
                .any(|identity| identity.subject == entry.value.person.subject)
        });
    }

    /// Forgets those nobody finished in time; returns how many.
    pub fn sweep(&self, now: i64) -> usize {
        self.logins
            .sweep(now)
            .saturating_add(self.sessions.sweep(now))
            .saturating_add(self.names.sweep(now))
    }

    /// How many are open: logins, those of sessions, and names to choose.
    #[must_use]
    pub fn len(&self) -> [usize; 3] {
        [self.logins.len(), self.sessions.len(), self.names.len()]
    }
}

/// A person taken out for a try with a name.
#[derive(Debug)]
pub struct NameTry(Entry<Bucket, Pending>);

impl NameTry {
    /// Who it is.
    #[must_use]
    pub const fn pending(&self) -> &Pending {
        &self.0.value
    }
}

/// Single sign-on of this process.
pub struct SingleSignOn {
    client: ProviderClient,
    env: Arc<dyn Environment + Send + Sync>,
    last: Mutex<Option<Last>>,
    flows: Flows,
    trouble_log: LogSampler,
}

impl fmt::Debug for SingleSignOn {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SingleSignOn")
            .field("client", &self.client)
            .field("flows", &self.flows.len())
            .finish_non_exhaustive()
    }
}

impl Default for SingleSignOn {
    fn default() -> Self {
        Self::new(ProviderClient::default(), Arc::new(ProcessEnvironment))
    }
}

/// A login that began: where the browser goes, and what to keep.
#[derive(Debug)]
pub struct Begun {
    state: Token,
    flow: Flow,
}

/// Why an answer gave no person.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Failure {
    /// It is not right.
    Refused,
    /// Nothing can be said about it: the provider or our set-up does not work.
    Unavailable,
    /// A new login was asked for, and the provider does not say when the person logged in: nobody guessed
    /// anything, and it cannot work until the operator sets the provider up for it (ADR 0054).
    NoLoginTime,
}

impl SingleSignOn {
    /// With this connection, and references to a secret read from `env`.
    #[must_use]
    pub fn new(client: ProviderClient, env: Arc<dyn Environment + Send + Sync>) -> Self {
        Self {
            client,
            env,
            last: Mutex::new(None),
            flows: Flows::with_capacity(CAPACITY),
            trouble_log: LogSampler::new(REJECTION_LOG_INTERVAL),
        }
    }

    /// The open logins.
    #[must_use]
    pub const fn flows(&self) -> &Flows {
        &self.flows
    }

    async fn read_keys(&self, provider: &Provider) -> Result<Arc<KeySet>, Trouble> {
        let address = &provider.jwks_uri;
        let answer = self
            .client
            .get(address.origin(), address.as_str(), MAX_KEY_SET)
            .await?;
        KeySet::read(&answer)
            .filter(|keys| !keys.is_empty())
            .map(Arc::new)
            .ok_or(Trouble::Keys)
    }

    async fn read(&self, issuer: &ProviderUrl, now: i64) -> Result<Known, Trouble> {
        let document = self
            .client
            .get(issuer.origin(), &issuer.discovery(), MAX_ANSWER)
            .await?;
        let provider = Provider::read(&document, issuer).map_err(Trouble::Discovery)?;
        let keys = self.read_keys(&provider).await?;
        Ok(Known {
            provider: Arc::new(provider),
            keys,
            read_at: now,
            keys_asked_at: now,
        })
    }

    /// The provider, from memory or asked now.
    async fn known(&self, issuer: &ProviderUrl, now: i64) -> Result<Known, Trouble> {
        let mut last = self.last.lock().await;
        match &*last {
            Some(Last::Known(known))
                if known.provider.issuer == *issuer && within(known.read_at, now, KNOWN_FOR_MS) =>
            {
                return Ok(known.clone());
            }
            Some(Last::Failed {
                issuer: failed,
                at,
                trouble,
            }) if failed == issuer && within(*at, now, FAILED_FOR_MS) => return Err(*trouble),
            _ => {}
        }
        let read = self.read(issuer, now).await;
        *last = Some(match &read {
            Ok(known) => Last::Known(known.clone()),
            Err(trouble) => {
                tracing::error!(target: "stuffcloud::security", reason = %trouble, "the sign-in provider cannot be used: check the settings group oidc and the provider");
                Last::Failed {
                    issuer: issuer.clone(),
                    at: now,
                    trouble: *trouble,
                }
            }
        });
        read
    }

    /// The keys read again after a token named one that is not in `old`; `None` when they were read
    /// a moment ago or cannot be read.
    async fn newer_keys(&self, old: &Known, now: i64) -> Option<Arc<KeySet>> {
        let mut last = self.last.lock().await;
        let Some(Last::Known(known)) = last.as_mut() else {
            return None;
        };
        if known.provider.issuer != old.provider.issuer {
            return None;
        }
        if !Arc::ptr_eq(&known.keys, &old.keys) {
            return Some(Arc::clone(&known.keys));
        }
        if within(known.keys_asked_at, now, KEYS_EVERY_MS) {
            return None;
        }
        // Before the question, so that one that is given up counts too.
        known.keys_asked_at = now;
        let keys = self.read_keys(&known.provider).await.ok()?;
        known.keys = Arc::clone(&keys);
        Some(keys)
    }

    /// Says in the log, at most every few seconds, why an answer could not be judged.
    fn log_trouble(&self, reason: &dyn fmt::Display) {
        if let Some(suppressed) = self.trouble_log.admit() {
            tracing::error!(target: "stuffcloud::security", %reason, suppressed, "a login through the provider could not be checked");
        }
    }
}

/// The answer when the provider does not work.
pub(crate) fn unavailable() -> Problem {
    Problem::with_detail(
        ProblemKind::ProviderUnavailable,
        "the sign-in provider does not answer as it should; try again later or log in another way",
    )
}

/// The provider of `issuer`; `None` when it does not work, which is in the log. The question goes on when
/// whoever asked hangs up, so nobody can keep the answer from the others, or have it asked again and again.
async fn known(state: &AppState, issuer: &ProviderUrl, now: i64) -> Option<Known> {
    let (state, issuer) = (state.clone(), issuer.clone());
    tokio::spawn(async move { state.single_sign_on().known(&issuer, now).await })
        .await
        .ok()?
        .ok()
}

/// The answer when the provider does not say when a person logged in.
pub(crate) fn without_login_time() -> Problem {
    Problem::with_detail(
        ProblemKind::ProviderWithoutLoginTime,
        "the sign-in provider does not say when somebody logged in there (auth_time), so no account can be linked and no session confirmed through it; nothing was changed, and the operator has to set the provider up",
    )
}

/// Begins a login: the address the browser goes to, and what is kept until it comes back. `reauthenticate`:
/// whoever has a session at the provider has to log in there again.
///
/// # Errors
///
/// 503 when the provider does not work.
pub async fn begin(
    state: &AppState,
    setup: &Setup,
    reauthenticate: bool,
) -> Result<(String, Begun), Problem> {
    let known = known(state, &setup.issuer, state.now_millis())
        .await
        .ok_or_else(unavailable)?;
    let begun = Begun {
        state: new_token()?,
        flow: Flow {
            nonce: new_token()?,
            verifier: new_token()?,
            // Now and not before the question to the provider, which may have taken seconds.
            started_at: state.now_millis(),
            etag: setup.etag.clone(),
        },
    };
    let address = authorization_url(
        &known.provider,
        &Authorization {
            client_id: &setup.oidc.client_id,
            redirect_uri: &redirect_uri(&state.auth().app_origin),
            scopes: &setup.oidc.scopes,
            state: &begun.state,
            nonce: &begun.flow.nonce,
            verifier: &begun.flow.verifier,
            reauthenticate,
        },
    );
    Ok((address, begun))
}

/// The tries a person gets who has to choose a name.
pub(crate) fn pending(person: Person, browser: &Token, etag: String) -> Pending {
    Pending {
        person,
        browser: token_hash(browser),
        etag,
        tries: MAX_NAME_TRIES,
    }
}

fn refused(reason: &'static str) -> Failure {
    tracing::info!(target: "stuffcloud::security", reason, "a login through the provider was refused");
    Failure::Refused
}

/// What a refusal of the token endpoint is about: `Ok` for the code of the browser, `Err` for the provider or
/// our set-up. The names are ours.
fn token_refusal(status: u16, body: &[u8]) -> Result<&'static str, &'static str> {
    match token_error(body) {
        about_the_code @ ("invalid_grant" | "invalid_request") => Ok(about_the_code),
        // Without a name we know: 401 is for a client that is not let in (RFC 6749, section 5.2).
        "other" if status == 401 => Err("invalid_client"),
        "other" => Err(CallError::Status(status).code()),
        about_us => Err(about_us),
    }
}

/// Exchanges the answer the browser brought back for the person who logged in.
///
/// # Errors
///
/// A [`Failure`]; why is in the log.
pub async fn person(
    state: &AppState,
    setup: &Setup,
    flow: &Flow,
    answer: &ProviderAnswer,
    reauthenticate: bool,
) -> Result<Person, Failure> {
    if flow.etag != setup.etag {
        return Err(refused("settings_changed"));
    }
    let sso = state.single_sign_on();
    let Some(known) = known(state, &setup.issuer, state.now_millis()).await else {
        return Err(Failure::Unavailable);
    };
    match &answer.iss {
        Some(named) if named != setup.issuer.as_str() => return Err(refused("answer_issuer")),
        None if known.provider.names_issuer => return Err(refused("answer_issuer")),
        _ => {}
    }
    let secret = match setup.client_secret(state.vault(), &*sso.env) {
        Ok(secret) => secret,
        Err(error) => {
            sso.log_trouble(&error);
            return Err(Failure::Unavailable);
        }
    };
    let request = token_request(
        &known.provider,
        &Exchange {
            client_id: &setup.oidc.client_id,
            client_secret: secret.as_ref(),
            redirect_uri: &redirect_uri(&state.auth().app_origin),
            code: &answer.code,
            verifier: &flow.verifier,
        },
    );
    let endpoint = &known.provider.token_endpoint;
    let answered = sso
        .client
        .exchange_code(endpoint.origin(), endpoint.as_str(), &request, MAX_ANSWER)
        .await;
    let answered = match answered {
        Ok(answered) if answered.status.is_client_error() => {
            return Err(
                match token_refusal(answered.status.as_u16(), &answered.body) {
                    Ok(reason) => refused(reason),
                    Err(reason) => {
                        sso.log_trouble(&reason);
                        Failure::Unavailable
                    }
                },
            );
        }
        Ok(answered) if answered.status.as_u16() != 200 => {
            sso.log_trouble(&CallError::Status(answered.status.as_u16()));
            return Err(Failure::Unavailable);
        }
        Ok(answered) => answered,
        Err(error) => {
            sso.log_trouble(&error);
            return Err(Failure::Unavailable);
        }
    };
    let Some(token) = id_token(&answered.body) else {
        return Err(refused("no_id_token"));
    };
    let now = state.now_millis();
    let expected = Expected {
        issuer: &setup.issuer,
        client_id: &setup.oidc.client_id,
        nonce: &flow.nonce,
        started_at: flow.started_at,
        now,
        reauthenticate,
        groups_claim: setup
            .oidc
            .groups_claim
            .as_deref()
            .filter(|_claim| !setup.oidc.roles.is_empty()),
    };
    let mut checked = verify(token.expose(), &known.keys, &expected);
    if checked == Err(Refusal::UnknownKey)
        && let Some(keys) = sso.newer_keys(&known, now).await
    {
        checked = verify(token.expose(), &keys, &expected);
    }
    match checked {
        Ok(identity) => Ok(Person {
            role: setup.oidc.role_of(&identity.groups),
            subject: identity.subject,
            proven_at: identity.authenticated_at,
            username: identity.username,
            email: identity.email,
        }),
        Err(refusal @ Refusal::NoAuthTime) => {
            sso.log_trouble(&refusal.code());
            Err(Failure::NoLoginTime)
        }
        Err(refusal) => Err(refused(refusal.code())),
    }
}

#[cfg(test)]
#[path = "single_sign_on_tests.rs"]
mod tests;
