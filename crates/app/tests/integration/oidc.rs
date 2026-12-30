//! Single sign-on end to end against a provider on a socket (A-06, ADR 0043): what a right login does, and
//! that no wrong one gets in, whoever is wrong: the browser, the provider, the person or the settings.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::http::Method;
use serde_json::{Value, json};
use stuffcloud_app::config::{LogFormat, LogLevel, MapEnvironment};
use stuffcloud_app::provider_client::ProviderClient;
use stuffcloud_app::single_sign_on::{FAILED_FOR_MS, KEYS_EVERY_MS, KNOWN_FOR_MS, SingleSignOn};
use stuffcloud_app::state::Clock;
use stuffcloud_core::oidc_login::FLOW_TTL_MS;
use stuffcloud_core::session::Role;
use tracing_subscriber::fmt::MakeWriter;

use crate::authenticator::Authenticator;
use crate::common::{APP_ORIGIN, Browser, Policy, Reply, TestApp, bearer, csrf_headers};
use crate::fake_provider::{CLIENT_SECRET, FakeProvider, Instead, Script};
use crate::mail::{FEATURES, METRICS, account, configure, until};
use crate::passkeys;
use crate::provider::{Key, b64, signed};
use crate::second_factor::{PASSWORD, post, rotated};

pub(crate) const SETTINGS: &str = "/api/v1/settings/oidc";
const OPTIONS: &str = "/api/v1/auth/oidc/options";
const LOGIN: &str = "/api/v1/auth/oidc";
const ACCOUNT: &str = "/api/v1/auth/oidc/account";
pub(crate) const STEP_UP_OPTIONS: &str = "/api/v1/auth/step-up/oidc/options";
pub(crate) const STEP_UP: &str = "/api/v1/auth/step-up/oidc";
pub(crate) const IDENTITIES: &str = "/api/v1/account/identities";
const LINK_OPTIONS: &str = "/api/v1/account/identities/options";
pub(crate) const PASSPHRASE: &str = "an old passphrase";

#[derive(Clone, Default)]
struct Log(Arc<Mutex<Vec<u8>>>);

impl std::io::Write for Log {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(data);
        Ok(data.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl<'w> MakeWriter<'w> for Log {
    type Writer = Self;

    fn make_writer(&'w self) -> Self::Writer {
        self.clone()
    }
}

/// An app with single sign-on through a provider of its own.
pub(crate) struct Sso {
    pub(crate) app: TestApp,
    pub(crate) provider: FakeProvider,
    pub(crate) admin: Browser,
    log: Log,
    /// Every test here listens on its thread, so none hides the call sites from the others (#262).
    _listening: tracing::subscriber::DefaultGuard,
}

/// A browser that began a login: its cookie and the address it was sent to.
pub(crate) struct Begun {
    headers: Vec<(String, String)>,
    address: String,
}

fn with_cookie(mut headers: Vec<(String, String)>, cookie: &str) -> Vec<(String, String)> {
    let given = headers
        .iter_mut()
        .find(|(name, _)| name == "cookie")
        .unwrap();
    given.1 = format!("{}; {cookie}", given.1);
    headers
}

/// The value of a cookie the answer sets, as the browser sends it back.
fn kept_cookie(reply: &Reply) -> String {
    let set = reply
        .set_cookies()
        .into_iter()
        .find(|set| set.starts_with("__Host-stuffcloud-oidc="))
        .unwrap();
    for part in [
        "Secure",
        "HttpOnly",
        "Path=/",
        "SameSite=Strict",
        "Max-Age=600",
    ] {
        assert!(set.split("; ").any(|has| has == part), "{part}");
    }
    set.split(';').next().unwrap().to_owned()
}

/// A connection to the provider that knows the client secret.
fn connection(timeout: Duration) -> SingleSignOn {
    let env = MapEnvironment::default().with("STUFFCLOUD_SECRET_OIDC", CLIENT_SECRET);
    let client = ProviderClient::with_limits(timeout, Vec::new());
    SingleSignOn::new(client, Arc::new(env))
}

/// What the token endpoint says to a client secret that was changed there.
fn wrong_secret() -> Instead {
    Instead::Status(401, "{\"error\":\"invalid_client\"}".to_owned())
}

impl Sso {
    /// With the settings changed by `change` and an answer awaited for `timeout`.
    async fn with(timeout: Duration, change: impl FnOnce(&mut Value)) -> Self {
        Self::on(TestApp::frozen(Policy::Production), timeout, change).await
    }

    /// The same on this app.
    async fn on(app: TestApp, timeout: Duration, change: impl FnOnce(&mut Value)) -> Self {
        let log = Log::default();
        let listening = tracing::subscriber::set_default(stuffcloud_app::telemetry::subscriber(
            LogLevel::Debug,
            LogFormat::Json,
            log.clone(),
        ));
        let provider = FakeProvider::start(Arc::clone(&app.clock)).await;
        let app = app.with_single_sign_on(connection(timeout));
        let root = account(&app, "root", None, Role::Admin).await;
        let admin = app.session_for(root.id);
        let sso = Self {
            app,
            provider,
            admin,
            log,
            _listening: listening,
        };
        let mut settings = sso.settings();
        change(&mut settings);
        assert_eq!(sso.configure(&settings).await.status, 201);
        sso
    }

    pub(crate) async fn new() -> Self {
        Self::with(Duration::from_secs(5), |_settings| {}).await
    }

    /// Groups give roles.
    pub(crate) async fn with_roles() -> Self {
        Self::with(Duration::from_secs(5), |settings| {
            settings["groups_claim"] = json!("groups");
            settings["roles"] = json!([
                {"group": "admins", "role": "admin"},
                {"group": "helpers", "role": "moderator"},
            ]);
        })
        .await
    }

    pub(crate) fn settings(&self) -> Value {
        json!({
            "name": "Login of the example",
            "issuer": self.provider.issuer,
            "client_id": "stuffcloud",
            "client_secret": {"ref": "STUFFCLOUD_SECRET_OIDC"},
            "scopes": ["profile", "email"],
            "provisioning": "create",
            "groups_claim": null,
            "roles": [],
        })
    }

    pub(crate) async fn configure(&self, settings: &Value) -> Reply {
        let id = self.admin.session.user.id;
        let headers = self.app.session_for(id).write_headers();
        self.app
            .call(Method::PUT, SETTINGS, &headers, Some(settings))
            .await
    }

    async fn begin(&self) -> Begun {
        let reply = post(&self.app, OPTIONS, &csrf_headers(), None).await;
        assert_eq!(reply.status, 200, "{}", reply.text());
        let until = self.app.clock.now_millis() + FLOW_TTL_MS;
        let until = stuffcloud_app::resource::rfc3339(until).unwrap();
        assert_eq!(reply.json()["expires_at"], until.as_str());
        Begun {
            headers: with_cookie(csrf_headers(), &kept_cookie(&reply)),
            address: reply.json()["authorization_url"]
                .as_str()
                .unwrap()
                .to_owned(),
        }
    }

    /// A whole login of a person whose token says `claims`.
    pub(crate) async fn log_in(&self, claims: &Value) -> (Begun, Reply) {
        let begun = self.begin().await;
        let answer = self.provider.log_in(&begun.address, claims);
        let reply = post(&self.app, LOGIN, &begun.headers, Some(&answer)).await;
        (begun, reply)
    }

    /// The account of a login that worked.
    pub(crate) async fn enters(&self, claims: &Value) -> Browser {
        let (_begun, reply) = self.log_in(claims).await;
        assert_eq!(reply.status, 200, "{}", reply.text());
        browser_of(&self.app, &reply).await
    }

    async fn refused(&self, claims: &Value) {
        let (_begun, reply) = self.log_in(claims).await;
        is_refusal(&reply);
    }

    /// Begins with a session and logs in to the provider.
    pub(crate) async fn answer_for(&self, path: &str, browser: &Browser, claims: &Value) -> Value {
        let reply = post(&self.app, path, &browser.write_headers(), None).await;
        assert_eq!(reply.status, 200, "{}", reply.text());
        assert_eq!(reply.set_cookies(), [""; 0]);
        let address = reply.json()["authorization_url"]
            .as_str()
            .unwrap()
            .to_owned();
        self.provider.log_in(&address, claims)
    }

    /// Links after a new login at the provider, when `claims` do not say otherwise.
    pub(crate) async fn link(&self, browser: &Browser, claims: &Value) -> Reply {
        let mut now = json!({"auth_time": self.provider.now()});
        for (name, value) in claims.as_object().unwrap() {
            now[name] = value.clone();
        }
        self.finish_link(browser, &now).await
    }

    async fn finish_link(&self, browser: &Browser, claims: &Value) -> Reply {
        let answer = self.answer_for(LINK_OPTIONS, browser, claims).await;
        post(
            &self.app,
            IDENTITIES,
            &browser.write_headers(),
            Some(&answer),
        )
        .await
    }

    /// Links an account made here, and gives the browser its new tokens.
    pub(crate) async fn linked(&self, name: &str, role: Role, subject: &str) -> (i64, Browser) {
        let user = account(&self.app, name, None, role).await;
        let browser = self.app.session_for(user.id);
        let reply = self.link(&browser, &json!({"sub": subject})).await;
        assert_eq!(reply.status, 201, "{}", reply.text());
        (user.id, browser_of(&self.app, &reply).await)
    }

    fn role(&self, id: i64) -> Role {
        self.app.db.user(id).unwrap().unwrap().role
    }

    /// The audit rows with this action: actor, kind and key.
    pub(crate) fn rows(&self, action: &str) -> Vec<(Option<String>, String, String)> {
        let log = self.app.db.audit_log().unwrap().into_iter();
        log.filter(|row| row.action == action)
            .map(|row| (row.actor, row.kind, row.key))
            .collect()
    }

    fn logged(&self) -> String {
        String::from_utf8(self.log.0.lock().unwrap().clone()).unwrap()
    }

    /// Whether there is nobody but the admin.
    fn is_empty(&self) -> bool {
        let people = stuffcloud_core::admin_account::AccountQuery::parse(None).unwrap();
        self.app.db.persons(&people).unwrap().accounts.len() == 1
    }
}

/// The browser that has the cookies of an answer.
pub(crate) async fn browser_of(app: &TestApp, reply: &Reply) -> Browser {
    let value = |name: &str| {
        let set = reply
            .set_cookies()
            .into_iter()
            .find(|set| set.starts_with(name))
            .unwrap();
        let text = set.split(';').next().unwrap().split_once('=').unwrap().1;
        stuffcloud_core::token::Token::parse(text.as_bytes()).unwrap()
    };
    let token = value("__Host-stuffcloud-session");
    let found = app
        .db
        .session_ids(user_id(app, &token.to_hex()).await)
        .unwrap();
    assert_ne!(found, [0; 0]);
    let owner = user_id(app, &token.to_hex()).await;
    Browser {
        session: stuffcloud_db::Session {
            id: 0,
            user: app.db.user(owner).unwrap().unwrap(),
            token_hash: stuffcloud_db::token_hash(&token),
            csrf_hash: stuffcloud_db::token_hash(&value("__Host-stuffcloud-csrf")),
            created_at: 0,
            last_seen_at: 0,
            stepped_up_at: None,
            hold: stuffcloud_core::policy::Hold::None,
        },
        token,
        csrf: value("__Host-stuffcloud-csrf"),
    }
}

/// Whose session this is, as the API says.
async fn user_id(app: &TestApp, session: &str) -> i64 {
    let cookie = format!("__Host-stuffcloud-session={session}");
    let reply = app
        .call(
            Method::GET,
            "/api/v1/account",
            &[("cookie".to_owned(), cookie)],
            None,
        )
        .await;
    let login = reply.json()["login"].as_str().unwrap().to_owned();
    let login = stuffcloud_core::account::Login::parse(&login).unwrap();
    app.db.user_by_login(&login).unwrap().unwrap().id
}

/// The one answer to every login that fails.
fn is_refusal(reply: &Reply) {
    let problem = reply.problem(401, "invalid-credentials");
    assert_eq!(
        problem["detail"],
        "the login through the provider was not accepted or has expired; try again"
    );
    assert_eq!(reply.set_cookies(), [""; 0]);
}

async fn password_login(app: &TestApp, name: &str) -> Reply {
    let body = json!({"login": name, "password": PASSPHRASE});
    post(app, "/api/v1/auth/login", &csrf_headers(), Some(&body)).await
}

#[tokio::test]
async fn the_first_login_makes_an_account_and_the_next_one_finds_it() {
    let sso = Sso::new().await;
    let alice = json!({
        "preferred_username": "Alice", "email": "alice@example.org", "email_verified": true,
    });
    let (_begun, reply) = sso.log_in(&alice).await;
    assert_eq!(reply.status, 200, "{}", reply.text());
    let state = reply.json();
    assert_eq!(state["user"]["login"], "alice");
    assert_eq!(state["user"]["role"], "user");
    let cookies = reply.set_cookies();
    assert_eq!(cookies.len(), 3);
    assert!(
        cookies
            .iter()
            .any(|set| set.starts_with("__Host-stuffcloud-oidc=;") && set.contains("Max-Age=0"))
    );
    let first = browser_of(&sso.app, &reply).await;
    let id = first.session.user.id;
    let profile = sso.app.db.profile(id).unwrap().unwrap();
    assert_eq!(profile.email.unwrap().as_str(), "alice@example.org");

    // The same person under another name and address, and another person with hers.
    let renamed =
        json!({"preferred_username": "bob", "email": "bob@example.org", "email_verified": true});
    assert_eq!(sso.enters(&renamed).await.session.user.id, id);
    let other = json!({
        "sub": "subject-2", "preferred_username": "carol",
        "email": "alice@example.org", "email_verified": true,
    });
    let carol = sso.enters(&other).await.session.user;
    assert_eq!(carol.login, "carol");
    assert_ne!(carol.id, id);
    assert_eq!(sso.app.db.profile(carol.id).unwrap().unwrap().email, None);
    let logins = sso.rows("identity.login");
    assert_eq!(logins.len(), 3);
    assert_eq!(logins[0].0, Some(format!("user:{id}")));

    // Discovery and keys once, a code each time.
    assert_eq!(sso.provider.asked("openid-configuration"), 1);
    assert_eq!(sso.provider.asked("jwks/"), 1);
    assert_eq!(sso.provider.asked("token/"), 3);
    sso.app.clock.advance(KNOWN_FOR_MS);
    let _again = sso.enters(&renamed).await;
    assert_eq!(sso.provider.asked("openid-configuration"), 2);
}

/// Each answer works once, in the browser that asked, for ten minutes, with the settings it began with.
#[tokio::test]
async fn an_answer_works_once_and_only_in_its_browser() {
    let sso = Sso::new().await;
    let alice = json!({"preferred_username": "alice"});
    let (begun, reply) = sso.log_in(&alice).await;
    assert_eq!(reply.status, 200);
    // The same answer again, and the state with a new code.
    let mut answer = sso.provider.log_in(&begun.address, &alice);
    is_refusal(&post(&sso.app, LOGIN, &begun.headers, Some(&answer)).await);

    // Two at once with the same state: one gets in.
    let begun = sso.begin().await;
    answer = sso.provider.log_in(&begun.address, &alice);
    let one = post(&sso.app, LOGIN, &begun.headers, Some(&answer));
    let two = post(&sso.app, LOGIN, &begun.headers, Some(&answer));
    let (one, two) = tokio::join!(one, two);
    let mut both = [one.status.as_u16(), two.status.as_u16()];
    both.sort_unstable();
    assert_eq!(both, [200, 401]);

    // Another browser, with its own cookie or none: the login is gone for the right one too.
    let other = sso.begin().await;
    for headers in [other.headers, csrf_headers()] {
        let begun = sso.begin().await;
        let answer = sso.provider.log_in(&begun.address, &alice);
        is_refusal(&post(&sso.app, LOGIN, &headers, Some(&answer)).await);
        is_refusal(&post(&sso.app, LOGIN, &begun.headers, Some(&answer)).await);
    }

    // Too late by one millisecond, and just in time.
    for (wait, status) in [(FLOW_TTL_MS, 401), (FLOW_TTL_MS - 1, 200)] {
        let begun = sso.begin().await;
        sso.app.clock.advance(wait);
        let answer = sso.provider.log_in(&begun.address, &alice);
        let reply = post(&sso.app, LOGIN, &begun.headers, Some(&answer)).await;
        assert_eq!(reply.status, status, "{wait}");
    }

    // The settings change on the way.
    let begun = sso.begin().await;
    let mut settings = sso.settings();
    settings["name"] = json!("Another name");
    assert_eq!(sso.configure(&settings).await.status, 200);
    let answer = sso.provider.log_in(&begun.address, &alice);
    is_refusal(&post(&sso.app, LOGIN, &begun.headers, Some(&answer)).await);
    assert!(sso.logged().contains("settings_changed"));
}

/// Tokens that say something wrong, and answers around them. Each gets the same refusal, and nothing is
/// written.
#[tokio::test]
async fn a_wrong_token_logs_nobody_in() {
    let sso = Sso::with_roles().await;
    let _alice = sso.enters(&json!({"preferred_username": "alice"})).await;
    let before = sso.app.db.audit_log().unwrap().len();
    let now = sso.provider.now();
    for (claims, reason) in [
        (json!({"nonce": "0".repeat(64)}), "nonce"),
        (json!({"nonce": null}), "nonce"),
        (json!({"aud": "somebody-else"}), "audience"),
        (json!({"aud": ["stuffcloud", "somebody-else"]}), "audience"),
        (json!({"azp": "somebody-else"}), "audience"),
        (json!({"iss": "https://id.example.com"}), "issuer"),
        (json!({"exp": now - 61}), "expired"),
        (json!({"iat": now - 3600}), "issued_at"),
        (json!({"iat": now + 3600}), "issued_at"),
        (json!({"sub": ""}), "subject"),
        (json!({"sub": "with\u{202e}tricks"}), "subject"),
        (json!({"groups": {"admins": true}}), "groups"),
        (json!({"groups": ["admins", 1]}), "groups"),
    ] {
        sso.refused(&claims).await;
        let reason = format!("\"reason\":\"{reason}\"");
        assert!(sso.logged().contains(&reason), "{reason}");
        // The address waits after twenty failures; that has its own test.
        sso.app.clock.advance(1000);
    }
    assert_eq!(sso.app.db.audit_log().unwrap().len(), before);
}

/// The signature is missing, made with what is public, or made by somebody else.
#[tokio::test]
async fn a_forged_token_logs_nobody_in() {
    fn unsigned(_script: &Script, claims: &str) -> String {
        let header = json!({"alg": "none", "typ": "JWT"}).to_string();
        format!("{}.{}.", b64(header.as_bytes()), b64(claims.as_bytes()))
    }
    fn hmac_with_the_public_key(script: &Script, claims: &str) -> String {
        use hmac::{Hmac, KeyInit, Mac};
        let mut header = script.header();
        header["alg"] = json!("HS256");
        let message = format!(
            "{}.{}",
            b64(header.to_string().as_bytes()),
            b64(claims.as_bytes())
        );
        let public = script.key.jwk(&script.key_id).to_string();
        let mut mac = Hmac::<sha2::Sha256>::new_from_slice(public.as_bytes()).unwrap();
        mac.update(message.as_bytes());
        format!("{message}.{}", b64(&mac.finalize().into_bytes()))
    }
    fn foreign_key(script: &Script, claims: &str) -> String {
        signed(&script.header(), claims, &Key::es256())
    }
    fn another_algorithm(script: &Script, claims: &str) -> String {
        let mut header = script.header();
        header["alg"] = json!("RS256");
        signed(&header, claims, &Key::rs256())
    }
    fn no_token(_script: &Script, _claims: &str) -> String {
        "not.a.token.at.all".to_owned()
    }
    let sso = Sso::new().await;
    for forge in [
        unsigned,
        hmac_with_the_public_key,
        foreign_key,
        another_algorithm,
        no_token,
    ] {
        sso.provider.script().forge = Some(forge);
        sso.refused(&json!({"preferred_username": "alice"})).await;
    }
    assert!(sso.is_empty());
    sso.provider.script().forge = None;
    let _alice = sso.enters(&json!({"preferred_username": "alice"})).await;
}

#[tokio::test]
async fn an_answer_that_names_another_issuer_is_refused() {
    let sso = Sso::new().await;
    let alice = json!({"preferred_username": "alice"});
    let send = async |iss: Option<&str>| {
        let begun = sso.begin().await;
        let mut answer = sso.provider.log_in(&begun.address, &alice);
        if let Some(iss) = iss {
            answer["iss"] = json!(iss);
        }
        post(&sso.app, LOGIN, &begun.headers, Some(&answer)).await
    };
    is_refusal(&send(Some("https://other.example.net")).await);
    assert_eq!(sso.provider.asked("token/"), 0, "the code went nowhere");
    assert_eq!(send(Some(&sso.provider.issuer)).await.status, 200);
    assert_eq!(send(None).await.status, 200);
    // A provider that announces it has to say it.
    sso.provider.script().discovery["authorization_response_iss_parameter_supported"] = json!(true);
    sso.app.clock.advance(KNOWN_FOR_MS);
    is_refusal(&send(None).await);
    assert_eq!(send(Some(&sso.provider.issuer)).await.status, 200);
}

/// What the browser sends is checked before anything is looked up.
#[tokio::test]
async fn the_documents_are_checked() {
    let sso = Sso::new().await;
    for (path, body, pointer) in [
        (LOGIN, json!({"state": "x", "code": "c"}), "/state"),
        (LOGIN, json!({"state": "0".repeat(64)}), "/code"),
        (
            LOGIN,
            json!({"state": "0".repeat(64), "code": "c".repeat(4097)}),
            "/code",
        ),
        (
            ACCOUNT,
            json!({"ticket": "0".repeat(64), "login": "a b"}),
            "/login",
        ),
    ] {
        let problem = post(&sso.app, path, &csrf_headers(), Some(&body))
            .await
            .problem(422, "validation-failed");
        assert_eq!(problem["errors"][0]["pointer"], pointer, "{path}");
    }
    assert_eq!(sso.provider.asked("token/"), 0);
}

/// A provider that does not work is a 503, not a refusal, and no stranger can make us ask again and again.
#[tokio::test]
async fn a_provider_that_fails_is_asked_only_now_and_then() {
    let sso = Sso::with(Duration::from_millis(300), |_settings| {}).await;
    let html = "<html>".to_owned();
    let elsewhere = sso
        .provider
        .script()
        .discovery
        .to_string()
        .replace("/application/o/token/", "@evil.example.net/token/");
    for (index, (end, instead)) in [
        ("openid-configuration", Instead::Status(500, html.clone())),
        ("openid-configuration", Instead::Status(200, html.clone())),
        ("openid-configuration", Instead::Status(200, elsewhere)),
        ("openid-configuration", Instead::Redirect),
        ("openid-configuration", Instead::Huge(64 * 1024 + 1)),
        (
            "openid-configuration",
            Instead::Slow(Duration::from_secs(2)),
        ),
        ("jwks/", Instead::Status(200, "{\"keys\":[]}".to_owned())),
        ("jwks/", Instead::Huge(256 * 1024 + 1)),
    ]
    .into_iter()
    .enumerate()
    {
        let _before = sso.provider.script().instead.insert(end, instead);
        for _stranger in 0..20 {
            let reply = post(&sso.app, OPTIONS, &csrf_headers(), None).await;
            reply.assert_problem(503, "provider-unavailable");
            assert_eq!(reply.set_cookies(), [""; 0]);
        }
        assert_eq!(sso.provider.asked("openid-configuration"), index + 1);
        sso.provider.script().instead.clear();
        // Remembered to the last millisecond.
        sso.app.clock.advance(FAILED_FOR_MS - 1);
        post(&sso.app, OPTIONS, &csrf_headers(), None)
            .await
            .assert_problem(503, "provider-unavailable");
        sso.app.clock.advance(1);
    }
    assert_eq!(
        sso.provider.asked("elsewhere"),
        0,
        "a redirect was followed"
    );
    let _begun = sso.begin().await;
    // The password still works, whatever the provider does: the way in for an emergency.
    assert_eq!(password_login(&sso.app, "root").await.status, 200);
}

/// The same for the exchange of a code.
#[tokio::test]
async fn a_token_endpoint_that_fails_is_no_refusal() {
    let sso = Sso::with(Duration::from_millis(300), |_settings| {}).await;
    let alice = json!({"preferred_username": "alice"});
    for (instead, status) in [
        (Instead::Status(500, "down".to_owned()), 503),
        (Instead::Redirect, 503),
        (Instead::Huge(64 * 1024 + 1), 503),
        (Instead::Slow(Duration::from_secs(2)), 503),
        (
            Instead::Status(400, "{\"error\":\"invalid_grant\"}".to_owned()),
            401,
        ),
        (wrong_secret(), 503),
        (
            Instead::Status(400, "{\"error\":\"unauthorized_client\"}".to_owned()),
            503,
        ),
        (Instead::Status(429, "busy".to_owned()), 503),
        (Instead::Status(200, "{}".to_owned()), 401),
        (Instead::Huge(64 * 1024), 401),
    ] {
        let _before = sso.provider.script().instead.insert("token/", instead);
        let (_begun, reply) = sso.log_in(&alice).await;
        assert_eq!(reply.status, status, "{}", reply.text());
    }
    assert_eq!(
        sso.provider.asked("elsewhere"),
        0,
        "a redirect was followed"
    );
    assert!(sso.is_empty());
}

/// The provider goes away between the start and the end of a login: no refusal, and it is counted.
#[tokio::test]
async fn a_provider_that_is_gone_when_the_answer_comes_is_no_refusal() {
    let sso = Sso::new().await;
    let _begun = sso.begin().await;
    sso.app.clock.advance(KNOWN_FOR_MS - 1000);
    let begun = sso.begin().await;
    let answer = sso.provider.log_in(&begun.address, &json!({}));
    sso.app.clock.advance(1000);
    let down = Instead::Status(500, String::new());
    let _before = sso
        .provider
        .script()
        .instead
        .insert("openid-configuration", down);
    let reply = post(&sso.app, LOGIN, &begun.headers, Some(&answer)).await;
    reply.assert_problem(503, "provider-unavailable");
    assert_eq!(sso.provider.asked("token/"), 0);
    let metrics = sso.app.get(METRICS).await.text();
    let line = "stuffcloud_auth_rejections_total{reason=\"provider_unavailable\"} 1";
    assert!(metrics.contains(line));
}

/// Whoever sends wrong answers has to wait, and the provider hears no more of them.
#[tokio::test]
async fn a_stranger_cannot_have_the_provider_asked_without_a_bound() {
    let sso = Sso::new().await;
    let mut statuses = Vec::new();
    for _attempt in 0..30 {
        let begun = sso.begin().await;
        let mut answer = sso.provider.log_in(&begun.address, &json!({}));
        answer["code"] = json!("a guess");
        let reply = post(&sso.app, LOGIN, &begun.headers, Some(&answer)).await;
        statuses.push(reply.status.as_u16());
    }
    assert_eq!(statuses[..21], [401; 21]);
    assert_eq!(statuses[21..], [429; 9]);
    assert_eq!(sso.provider.asked("token/"), 21);
    // And with a provider that is down.
    let sso = Sso::new().await;
    let down = Instead::Status(500, String::new());
    let _before = sso.provider.script().instead.insert("token/", down);
    for attempt in 0..30 {
        let (_begun, reply) = sso.log_in(&json!({})).await;
        assert_eq!(
            reply.status,
            if attempt < 21 { 503 } else { 429 },
            "{attempt}"
        );
    }
    // The last one was not sent, and once the provider works the address waits a minute at most.
    assert_eq!(sso.provider.asked("token/"), 21);
}

/// #448: a client secret that was changed at the provider is nobody's guess. It holds back no login with a
/// password, which is the way in for that case, and the log says what is wrong.
#[tokio::test]
async fn a_wrong_client_secret_does_not_lock_the_login_with_a_password() {
    let sso = Sso::new().await;
    let _before = sso
        .provider
        .script()
        .instead
        .insert("token/", wrong_secret());
    let alice = json!({"preferred_username": "alice"});
    for attempt in 0..40 {
        let (_begun, reply) = sso.log_in(&alice).await;
        if attempt < 21 {
            reply.assert_problem(503, "provider-unavailable");
        } else {
            reply.assert_problem(429, "too-many-requests");
        }
    }
    // Every guess that the address has free is still there: twenty, and the right password after them.
    for guess in 0..20 {
        let body = json!({"login": format!("nobody-{guess}"), "password": "not the passphrase"});
        post(&sso.app, "/api/v1/auth/login", &csrf_headers(), Some(&body))
            .await
            .assert_problem(401, "invalid-credentials");
    }
    assert_eq!(password_login(&sso.app, "root").await.status, 200);
    let log = sso.logged();
    assert!(log.contains("\"reason\":\"invalid_client\""), "no cause");
    assert!(!log.contains("canary-7b1e"), "the log has the secret");

    // The secret is right again: after a second the first login that is judged ends the count.
    sso.provider.script().instead.clear();
    sso.app.clock.advance(1000);
    let _alice = sso.enters(&alice).await;
    let _before = sso
        .provider
        .script()
        .instead
        .insert("token/", wrong_secret());
    for _attempt in 0..21 {
        let (_begun, reply) = sso.log_in(&alice).await;
        reply.assert_problem(503, "provider-unavailable");
    }
}

/// The same for a session that wants to confirm itself: its password still does.
#[tokio::test]
async fn a_wrong_client_secret_does_not_lock_the_step_up_with_a_password() {
    let sso = Sso::new().await;
    let (_id, alice) = sso.linked("alice", Role::User, "alice").await;
    let _before = sso
        .provider
        .script()
        .instead
        .insert("token/", wrong_secret());
    for attempt in 0..25 {
        let answer = sso
            .answer_for(STEP_UP_OPTIONS, &alice, &json!({"sub": "alice"}))
            .await;
        let reply = post(&sso.app, STEP_UP, &alice.write_headers(), Some(&answer)).await;
        assert_eq!(
            reply.status,
            if attempt < 21 { 503 } else { 429 },
            "{attempt}"
        );
    }
    assert_eq!(sso.rows("access.denied"), []);
    let password = json!({"password": PASSPHRASE});
    let path = "/api/v1/auth/step-up";
    let reply = post(&sso.app, path, &alice.write_headers(), Some(&password)).await;
    assert_eq!(reply.status, 200, "{}", reply.text());
    assert_eq!(password_login(&sso.app, "root").await.status, 200);
}

/// Whoever closes the page while a slow provider is asked has guessed nothing. The provider was asked, so it
/// is not free either.
#[tokio::test]
async fn a_hang_up_is_no_guess() {
    let sso = Sso::new().await;
    let slow = Instead::Slow(Duration::from_mins(1));
    let _before = sso.provider.script().instead.insert("token/", slow);
    for attempt in 1..=21 {
        let begun = sso.begin().await;
        let answer = sso.provider.log_in(&begun.address, &json!({}));
        tokio::select! {
            reply = post(&sso.app, LOGIN, &begun.headers, Some(&answer)) => {
                panic!("the provider never answers: {}", reply.status)
            }
            () = async {
                while sso.provider.asked("token/") < attempt {
                    tokio::time::sleep(Duration::from_millis(1)).await;
                }
            } => {}
        }
    }
    let (_begun, reply) = sso.log_in(&json!({})).await;
    reply.assert_problem(429, "too-many-requests");
    assert_eq!(sso.provider.asked("token/"), 21);
    assert_eq!(password_login(&sso.app, "root").await.status, 200);
}

/// A key the provider took back is in the memory of the app for up to an hour (`docs/OIDC.md`). A restart
/// ends that at once.
#[tokio::test]
async fn a_restart_forgets_a_key_that_was_taken_back() {
    let mut sso = Sso::new().await;
    let alice = json!({"preferred_username": "alice"});
    let _first = sso.enters(&alice).await;
    // The provider shows another key only, and somebody signs with the old one.
    let others = json!({"keys": [Key::es256().jwk("key-2")]}).to_string();
    let _before = sso
        .provider
        .script()
        .instead
        .insert("jwks/", Instead::Status(200, others));
    sso.app.clock.advance(KNOWN_FOR_MS - 1);
    let _known = sso.enters(&alice).await;
    let timeout = Duration::from_secs(5);
    let keys = crate::common::vault(&[("k1", 1)]);
    sso.app = sso
        .app
        .restarted(keys)
        .with_single_sign_on(connection(timeout));
    sso.refused(&alice).await;
    assert!(sso.logged().contains("\"reason\":\"unknown_key\""));
}

/// One address begins as often as it likes: only its own last logins stay open, and those of sessions are
/// not touched.
#[tokio::test]
async fn a_stranger_cannot_fill_the_open_logins() {
    let sso = Sso::new().await;
    let alice = account(&sso.app, "alice", None, Role::User).await;
    let browser = sso.app.session_for(alice.id);
    let answer = sso
        .answer_for(
            LINK_OPTIONS,
            &browser,
            &json!({"sub": "alice", "auth_time": sso.provider.now()}),
        )
        .await;
    let first = sso.begin().await;
    for _login in 0..70 {
        let _begun = sso.begin().await;
    }
    assert_eq!(sso.app.state.single_sign_on().flows().len(), [64, 1, 0]);
    let late = sso.provider.log_in(&first.address, &json!({}));
    is_refusal(&post(&sso.app, LOGIN, &first.headers, Some(&late)).await);
    let linked = post(
        &sso.app,
        IDENTITIES,
        &browser.write_headers(),
        Some(&answer),
    )
    .await;
    assert_eq!(linked.status, 201, "{}", linked.text());
    // What nobody finishes goes with the periodic purge.
    sso.app.clock.advance(FLOW_TTL_MS);
    let _purged = stuffcloud_app::maintenance::purge_once(&sso.app.state).await;
    assert_eq!(sso.app.state.single_sign_on().flows().len(), [0, 0, 0]);
}

/// The provider changes its key: the first token with the new one has the keys read again, but not each.
#[tokio::test]
async fn a_new_key_is_read_once_a_minute_at_most() {
    let sso = Sso::new().await;
    let alice = json!({"preferred_username": "alice"});
    let _first = sso.enters(&alice).await;
    let change = |id: &str| {
        let mut script = sso.provider.script();
        script.key = Key::es256();
        id.clone_into(&mut script.key_id);
    };
    change("key-2");
    sso.refused(&alice).await;
    assert_eq!(sso.provider.asked("jwks/"), 1, "read a moment ago");
    sso.app.clock.advance(KEYS_EVERY_MS);
    let _second = sso.enters(&alice).await;
    assert_eq!(sso.provider.asked("jwks/"), 2);
    change("key-3");
    sso.app.clock.advance(KEYS_EVERY_MS - 1);
    sso.refused(&alice).await;
    assert_eq!(sso.provider.asked("jwks/"), 2);
    sso.app.clock.advance(1);
    // Keys that cannot be read leave the old ones.
    let broken = Instead::Status(500, String::new());
    let _before = sso.provider.script().instead.insert("jwks/", broken);
    sso.refused(&alice).await;
    sso.provider.script().instead.clear();
    sso.app.clock.advance(KEYS_EVERY_MS);
    let _third = sso.enters(&alice).await;
    assert_eq!(sso.provider.asked("openid-configuration"), 1);
}

/// The groups set the role at every login, and a demotion does all that one by an admin does (ADR 0033, 0037
/// and 0041).
#[tokio::test]
async fn the_groups_decide_the_role() {
    let sso = Sso::with_roles().await;
    let member = |groups: &Value| json!({"preferred_username": "alice", "groups": groups});
    let alice = sso.enters(&member(&json!(["admins", "x"]))).await;
    let id = alice.session.user.id;
    assert_eq!(sso.role(id), Role::Admin);
    let by_provider = Some(format!("user:{id}/provider"));
    let changes = || {
        let rows = sso.rows("user.role_changed");
        assert!(rows.iter().all(|(actor, _, _)| *actor == by_provider));
        rows.len()
    };
    assert_eq!(changes(), 1);
    // She has a session, a token and an invitation as an admin, and there is a service account.
    let token = sso.app.token_for(id, "ci", &["admin:users:write"], None);
    let _service = sso
        .app
        .service_token("robot", Role::Admin, &["admin:users:write"]);
    let invited = post(
        &sso.app,
        "/api/v1/admin/invitations",
        &alice.write_headers(),
        Some(&json!({})),
    )
    .await;
    assert_eq!(invited.status, 201, "{}", invited.text());

    let warning = "took the role of an admin away";
    assert!(!sso.logged().contains(warning));
    let demoted = sso.enters(&member(&json!("helpers"))).await;
    assert_eq!(sso.role(id), Role::Moderator);
    assert_eq!(changes(), 2);
    let old = sso
        .app
        .call(Method::GET, "/api/v1/account", &alice.read_headers(), None)
        .await;
    old.assert_problem(401, "unauthenticated");
    let users = "/api/v1/admin/users";
    let with_token = sso
        .app
        .call(Method::GET, users, &[bearer(&token)], None)
        .await;
    assert!([401, 403].contains(&with_token.status.as_u16()));
    let invitations = sso
        .app
        .call(
            Method::GET,
            "/api/v1/admin/invitations",
            &sso.admin.read_headers(),
            None,
        )
        .await;
    assert_eq!(invitations.json()["invitations"], json!([]));
    assert!(sso.logged().contains(warning));
    sso.app
        .call(Method::GET, users, &demoted.read_headers(), None)
        .await
        .assert_problem(403, "forbidden");
    // A former admin gets no reset link from an admin (ADR 0037).
    let headers = sso
        .app
        .session_for(sso.admin.session.user.id)
        .write_headers();
    let link = format!("{users}/alice/password-reset");
    post(&sso.app, &link, &headers, None)
        .await
        .assert_problem(403, "forbidden");

    // No group, no claim: an ordinary account. And up again.
    for claims in [member(&json!([])), json!({"preferred_username": "alice"})] {
        let _login = sso.enters(&claims).await;
        assert_eq!(sso.role(id), Role::User);
    }
    let _login = sso.enters(&member(&json!(["helpers", "admins"]))).await;
    assert_eq!(sso.role(id), Role::Admin);
}

/// The last admin who can log in without the provider keeps the role: the login is refused like any other,
/// and there is a row for the admin to find.
#[tokio::test]
async fn the_groups_never_take_the_last_usable_admin() {
    let sso = Sso::with_roles().await;
    let id = sso.admin.session.user.id;
    let browser = sso.app.session_for(id);
    let linked = sso.link(&browser, &json!({"sub": "root"})).await;
    assert_eq!(linked.status, 201, "{}", linked.text());
    // An admin who can log in only through the provider is no help when it is down.
    let boss = json!({"preferred_username": "boss", "sub": "boss", "groups": ["admins"]});
    let _boss = sso.enters(&boss).await;
    let row = (
        Some(format!("user:{id}")),
        "user".to_owned(),
        id.to_string(),
    );
    for _attempt in 0..2 {
        sso.refused(&json!({"sub": "root", "groups": []})).await;
        assert_eq!(sso.role(id), Role::Admin);
        assert_eq!(
            sso.rows("login.refused_last_admin"),
            std::slice::from_ref(&row)
        );
    }
    assert_eq!(sso.rows("identity.login").len(), 1);
    let found = sso
        .app
        .call(
            Method::GET,
            "/api/v1/admin/audit?action=login.refused_last_admin",
            &sso.app.session_for(id).read_headers(),
            None,
        )
        .await;
    assert_eq!(found.json()["entries"].as_array().unwrap().len(), 1);
    assert_eq!(password_login(&sso.app, "root").await.status, 200);
    // With another one it goes through.
    let _other = account(&sso.app, "second", None, Role::Admin).await;
    let _root = sso.enters(&json!({"sub": "root", "groups": []})).await;
    assert_eq!(sso.role(id), Role::User);
}

#[tokio::test]
async fn a_disabled_account_stays_out() {
    let sso = Sso::with_roles().await;
    let (id, _browser) = sso.linked("alice", Role::User, "alice").await;
    sso.app.disable("alice");
    let before = sso.app.db.session_ids(id).unwrap();
    // Not even the groups of an admin help.
    sso.refused(&json!({"sub": "alice", "groups": ["admins"]}))
        .await;
    assert_eq!(sso.role(id), Role::User);
    assert_eq!(sso.app.db.session_ids(id).unwrap(), before);
    until(|| sso.rows("login.failed").len() == 1).await;
    assert_eq!(sso.rows("login.failed")[0].2, id.to_string());
}

/// #43, documented in docs/OIDC.md ("When somebody leaves"): nobody tells this app that a person was removed at
/// the provider. The ways in that the account has here go on with the role it had; disabling it ends them all.
#[tokio::test]
async fn whoever_is_removed_at_the_provider_stays_until_disabled_here() {
    const USERS: &str = "/api/v1/admin/users";
    let sso = Sso::with_roles().await;
    let app = &sso.app;
    let claims = json!({
        "preferred_username": "alice",
        "groups": ["admins"],
        "auth_time": sso.provider.now(),
    });
    let browser = sso.enters(&claims).await;
    let id = browser.session.user.id;
    let mut key = Authenticator::synced(APP_ORIGIN);
    let (_passkey, browser) = passkeys::register(app, &browser, &mut key, "Phone").await;
    let token = app.token_for(id, "ci", &["admin:users:read"], None);
    let reads = async |headers: &[(String, String)]| {
        let reply = app.call(Method::GET, USERS, headers, None).await;
        reply.status.as_u16()
    };

    // The provider takes the group away, or the whole person, so she does not come through it any more.
    // Long after the session of that login is over, the passkey is still a login of an admin.
    app.clock.advance(365 * 24 * 3_600_000);
    assert_eq!(reads(&browser.read_headers()).await, 401);
    let entered = passkeys::log_in(app, &mut key).await;
    assert_eq!(entered.status, 200, "{}", entered.text());
    let entered = browser_of(app, &entered).await;
    assert_eq!(sso.role(id), Role::Admin);
    assert_eq!(reads(&entered.read_headers()).await, 200);
    assert_eq!(reads(&[bearer(&token)]).await, 200);

    // What the guide tells the operator to do.
    let root = app.session_for(sso.admin.session.user.id);
    let off = json!({"role": "user", "state": "disabled"});
    let path = format!("{USERS}/alice");
    let written = app
        .call(Method::PUT, &path, &root.write_headers(), Some(&off))
        .await;
    assert_eq!(written.status, 200, "{}", written.text());
    assert_eq!(reads(&entered.read_headers()).await, 401);
    assert_eq!(reads(&[bearer(&token)]).await, 401);
    passkeys::log_in(app, &mut key)
        .await
        .assert_problem(401, "invalid-credentials");
}

/// ADR 0045: a deletion takes the link and all that was still open, so the next login makes a new account that has
/// nothing of the old one, not even its role.
#[tokio::test]
async fn a_deleted_account_comes_back_only_as_a_new_one() {
    let sso = Sso::with_roles().await;
    let _taken = account(&sso.app, "alice", None, Role::User).await;
    let claims = json!({
        "preferred_username": "alice", "groups": ["admins"],
        "email": "alice@example.org", "email_verified": true,
    });
    let choose = async |headers: &[(String, String)], ticket: &Value, name: &str| {
        let form = json!({"ticket": ticket, "login": name});
        post(&sso.app, ACCOUNT, headers, Some(&form)).await
    };
    // She began in two browsers and chose a name in one.
    let (first, asked) = sso.log_in(&claims).await;
    let (second, waiting) = sso.log_in(&claims).await;
    assert_eq!((asked.status.as_u16(), waiting.status.as_u16()), (202, 202));
    let made = choose(&first.headers, &asked.json()["ticket"], "alice-2").await;
    assert_eq!(made.status, 200, "{}", made.text());
    let old = browser_of(&sso.app, &made).await.session.user;
    assert_eq!(old.role, Role::Admin);
    let browser = sso.app.session_for(old.id);
    let _answer = sso.answer_for(STEP_UP_OPTIONS, &browser, &claims).await;
    let flows = sso.app.state.single_sign_on().flows();
    assert_eq!(flows.len(), [0, 1, 1]);

    // An admin without a password is not the one who has to stay; the one with a password is.
    let delete = async |browser: &Browser, query: &str, tag: Option<&str>| {
        let path = format!("/api/v1/account{query}");
        let mut headers = browser.write_headers();
        headers.extend(tag.map(|tag| ("if-match".to_owned(), tag.to_owned())));
        sso.app.call(Method::DELETE, &path, &headers, None).await
    };
    let root = sso.app.session_for(sso.admin.session.user.id);
    delete(&root, "?dry_run=true", None)
        .await
        .assert_problem(409, "last-admin");
    let asked = delete(&browser, "?dry_run=true", None).await;
    assert_eq!(asked.status, 200);
    assert_eq!(flows.len(), [0, 1, 1]);
    let gone = delete(&browser, "", asked.header("etag")).await;
    assert_eq!(gone.status, 200, "{}", gone.text());
    assert_eq!(gone.json()["deleted"]["identities"], 1);
    assert_eq!(gone.json()["deleted"]["password"], false);
    // Where the last mail goes.
    assert_eq!(gone.json()["deleted"]["email"], "alice@example.org");
    assert_eq!(flows.len(), [0, 0, 0]);
    is_refusal(&choose(&second.headers, &waiting.json()["ticket"], "alice-3").await);

    let again = json!({"preferred_username": "alice-2", "groups": []});
    let new = sso.enters(&again).await.session.user;
    assert_eq!((new.login.as_str(), new.role), ("alice-2", Role::User));
    assert_ne!(new.id, old.id);
    assert_eq!(sso.app.db.identities(new.id).unwrap().len(), 1);
}

/// #448: an account that has nothing but the provider gets its last mail too, at the address from there.
#[tokio::test]
async fn an_account_of_the_provider_gets_a_last_mail() {
    // Its clock stands still, unlike the one of `with_mail`.
    let app = TestApp::with_notices(Policy::Production);
    let sso = Sso::on(app, Duration::from_secs(5), |_settings| {}).await;
    let admin = sso.app.session_for(sso.admin.session.user.id);
    configure(&sso.app, &admin).await;
    let claims = json!({
        "preferred_username": "alice", "email": "alice@example.org", "email_verified": true,
    });
    let alice = sso.enters(&claims).await.session.user;
    let browser = sso.app.session_for(alice.id);
    let mut headers = browser.write_headers();
    let asked = sso
        .app
        .call(
            Method::DELETE,
            "/api/v1/account?dry_run=true",
            &headers,
            None,
        )
        .await;
    let tag = asked.json()["etag"].as_str().unwrap().to_owned();
    headers.push(("if-match".to_owned(), tag));
    let gone = sso
        .app
        .call(Method::DELETE, "/api/v1/account", &headers, None)
        .await;
    assert_eq!(gone.status, 200, "{}", gone.text());
    assert_eq!(gone.json()["deleted"]["password"], false);
    let last = || {
        let sent = sso.app.mail.sent().into_iter();
        sent.filter(|mail| mail.subject.contains("your account was deleted"))
            .collect::<Vec<_>>()
    };
    until(|| !last().is_empty()).await;
    let mails = last();
    assert_eq!(mails.len(), 1);
    assert_eq!(mails[0].to.as_str(), "alice@example.org");
    assert!(mails[0].text.contains("the account \"alice\" on"));
}

/// A name that is taken or is none is never the way into somebody's account: the person chooses another.
#[tokio::test]
async fn a_name_that_cannot_be_had_is_asked_for() {
    let sso = Sso::new().await;
    let alice = account(&sso.app, "alice", Some("alice@example.org"), Role::Admin).await;
    let _bob = account(&sso.app, "bob", None, Role::User).await;
    for (claims, taken) in [
        (json!({"preferred_username": "alice"}), json!("alice")),
        (json!({"preferred_username": "  ALICE "}), json!(null)),
        (json!({"preferred_username": "al\u{131}ce"}), json!(null)),
        (json!({"preferred_username": "\u{202e}ecila"}), json!(null)),
        (json!({"preferred_username": "a/../b"}), json!(null)),
        (json!({"preferred_username": "x".repeat(5000)}), json!(null)),
        (json!({"preferred_username": 7}), json!(null)),
        (json!({}), json!(null)),
    ] {
        let mut claims = claims;
        claims["email"] = json!("alice@example.org");
        claims["email_verified"] = json!(true);
        let (begun, reply) = sso.log_in(&claims).await;
        assert_eq!(reply.status, 202, "{}", reply.text());
        let body = reply.json();
        assert_eq!(body["taken"], taken, "{claims}");
        assert_eq!(
            kept_cookie(&reply),
            begun.headers[2].1.rsplit("; ").next().unwrap()
        );
        assert_eq!(reply.set_cookies().len(), 1);
    }
    assert_eq!(sso.rows("identity.linked").len(), 0);

    let (begun, reply) = sso.log_in(&json!({"preferred_username": "alice"})).await;
    let ticket = reply.json()["ticket"].clone();
    let choose = async |headers: &[(String, String)], name: &str| {
        let form = json!({"ticket": ticket, "login": name});
        post(&sso.app, ACCOUNT, headers, Some(&form)).await
    };
    for name in ["alice", "bob"] {
        let problem = choose(&begun.headers, name)
            .await
            .problem(422, "validation-failed");
        assert_eq!(problem["errors"][0]["pointer"], "/login");
        assert_eq!(problem["errors"][0]["code"], "taken");
        assert_eq!(problem["errors"][0]["detail"], "this login name is taken");
    }
    let made = choose(&begun.headers, "alice-2").await;
    assert_eq!(made.status, 200, "{}", made.text());
    let new = browser_of(&sso.app, &made).await.session.user;
    assert_eq!((new.login.as_str(), new.role), ("alice-2", Role::User));
    assert_ne!(new.id, alice.id);
    // Used up.
    is_refusal(&choose(&begun.headers, "alice-3").await);
}

#[tokio::test]
async fn a_ticket_for_a_name_is_for_one_browser_and_five_tries() {
    let sso = Sso::new().await;
    let _alice = account(&sso.app, "alice", None, Role::User).await;
    let ask = async |claims: Value| {
        let (begun, reply) = sso.log_in(&claims).await;
        assert_eq!(reply.status, 202, "{}", reply.text());
        (begun.headers, reply.json()["ticket"].clone())
    };
    let choose = async |headers: &[(String, String)], ticket: &Value, name: &str| {
        let form = json!({"ticket": ticket, "login": name});
        post(&sso.app, ACCOUNT, headers, Some(&form)).await
    };
    let (headers, ticket) = ask(json!({})).await;
    for _try in 0..5 {
        choose(&headers, &ticket, "alice")
            .await
            .assert_problem(422, "validation-failed");
    }
    is_refusal(&choose(&headers, &ticket, "new").await);
    // Another browser.
    let (headers, ticket) = ask(json!({})).await;
    is_refusal(&choose(&csrf_headers(), &ticket, "new").await);
    is_refusal(&choose(&headers, &ticket, "new").await);
    // Too late.
    let (headers, ticket) = ask(json!({})).await;
    sso.app.clock.advance(FLOW_TTL_MS);
    is_refusal(&choose(&headers, &ticket, "new").await);
    // The settings changed, whatever it was; and then they take nobody new any more.
    let mut settings = sso.settings();
    let (headers, ticket) = ask(json!({})).await;
    settings["name"] = json!("Another name");
    assert_eq!(sso.configure(&settings).await.status, 200);
    is_refusal(&choose(&headers, &ticket, "new").await);
    let (headers, ticket) = ask(json!({})).await;
    settings["provisioning"] = json!("linked-only");
    assert_eq!(sso.configure(&settings).await.status, 200);
    is_refusal(&choose(&headers, &ticket, "new").await);
    sso.refused(&json!({"preferred_username": "new"})).await;
    assert_eq!(sso.rows("identity.linked").len(), 0);
}

/// #448: a person who got two tickets while they were in the group of the admins, and used one, does not become
/// an admin again with the other one once they have left the group.
#[tokio::test]
async fn an_old_ticket_brings_no_role_back() {
    let sso = Sso::with_roles().await;
    let _taken = account(&sso.app, "alice", None, Role::User).await;
    let claims = json!({"preferred_username": "alice", "groups": ["admins"]});
    let (first, asked) = sso.log_in(&claims).await;
    let (second, waiting) = sso.log_in(&claims).await;
    assert_eq!((asked.status.as_u16(), waiting.status.as_u16()), (202, 202));
    let choose = async |headers: &[(String, String)], reply: &Reply, name: &str| {
        let form = json!({"ticket": reply.json()["ticket"], "login": name});
        post(&sso.app, ACCOUNT, headers, Some(&form)).await
    };
    let made = choose(&first.headers, &asked, "alice-2").await;
    assert_eq!(made.status, 200, "{}", made.text());
    let id = browser_of(&sso.app, &made).await.session.user.id;
    assert_eq!(sso.role(id), Role::Admin);
    let left = json!({"preferred_username": "alice", "groups": []});
    let _lowered = sso.enters(&left).await;
    assert_eq!(sso.role(id), Role::User);
    is_refusal(&choose(&second.headers, &waiting, "alice-3").await);
    assert_eq!(sso.role(id), Role::User);
}

/// An account made here is linked by whoever has a fresh session of it, and then logs in with it.
#[tokio::test]
async fn an_account_is_linked_and_unlinked() {
    let sso = Sso::new().await;
    let alice = account(&sso.app, "alice", None, Role::User).await;
    let browser = sso.app.session_for(alice.id);
    let elsewhere = sso.app.session_for(alice.id);
    let reply = sso.link(&browser, &json!({"sub": "alice"})).await;
    assert_eq!(reply.status, 201, "{}", reply.text());
    let linked = reply.json()["identity"].clone();
    assert_eq!(linked["issuer"], sso.provider.issuer.as_str());
    assert_eq!(linked["usable"], true);
    assert!(!reply.text().contains("subject"));
    let browser = browser_of(&sso.app, &reply).await;
    // The other session ended, the notice and the row are there.
    sso.app
        .call(Method::GET, IDENTITIES, &elsewhere.read_headers(), None)
        .await
        .assert_problem(401, "unauthenticated");
    let changes = "/api/v1/account/sign-in-changes";
    let read = async |browser: &Browser, path: &str| {
        let reply = sso
            .app
            .call(Method::GET, path, &browser.read_headers(), None)
            .await;
        assert_eq!(reply.status, 200, "{}", reply.text());
        reply.json()
    };
    assert_eq!(
        read(&browser, changes).await["changes"][0]["kind"],
        "provider_linked"
    );
    let entered = sso.enters(&json!({"sub": "alice"})).await;
    assert_eq!(entered.session.user.id, alice.id);
    let list = read(&browser, IDENTITIES).await;
    assert_eq!(list["identities"][0]["id"], linked["id"]);
    assert!(list["identities"][0]["last_login_at"].is_string());

    // A second one, and the same one for somebody else.
    let headers = browser.write_headers();
    post(&sso.app, LINK_OPTIONS, &headers, None)
        .await
        .assert_problem(409, "conflict");
    let bob = account(&sso.app, "bob", None, Role::User).await;
    let his = sso.app.session_for(bob.id);
    sso.link(&his, &json!({"sub": "alice"}))
        .await
        .assert_problem(409, "conflict");
    let denied = (
        Some(format!("user:{}", bob.id)),
        "identity".to_owned(),
        "link:provider_taken".to_owned(),
    );
    assert_eq!(sso.rows("access.denied"), [denied]);

    let path = format!("{IDENTITIES}/{}", linked["id"].as_str().unwrap());
    let remove = async |browser: &Browser, path: &str| {
        sso.app
            .call(Method::DELETE, path, &browser.write_headers(), None)
            .await
    };
    remove(&his, &path).await.assert_problem(404, "not-found");
    for odd in ["0", "+1", "01", "x", "99999999999999999999"] {
        remove(&browser, &format!("{IDENTITIES}/{odd}"))
            .await
            .assert_problem(404, "not-found");
    }
    let dry = remove(&browser, &format!("{path}?dry_run=true")).await;
    assert_eq!(dry.json(), json!({"result": "deleted", "dry_run": true}));
    let browser = rotated(&browser, &remove(&browser, &path).await);
    assert_eq!(read(&browser, IDENTITIES).await, json!({"identities": []}));
    assert_eq!(
        read(&browser, changes).await["changes"][0]["kind"],
        "provider_unlinked"
    );
    // The person is a stranger again.
    let mut settings = sso.settings();
    settings["provisioning"] = json!("linked-only");
    assert_eq!(sso.configure(&settings).await.status, 200);
    sso.refused(&json!({"sub": "alice"})).await;
}

/// Whoever has only the provider cannot remove it, and an account that came from there has no other way.
#[tokio::test]
async fn the_last_way_in_stays() {
    let sso = Sso::new().await;
    let claims = json!({"preferred_username": "alice", "auth_time": sso.provider.now()});
    let alice = sso.enters(&claims).await;
    let id = sso.app.db.identities(alice.session.user.id).unwrap()[0].id;
    let path = format!("{IDENTITIES}/{id}");
    let refused = sso
        .app
        .call(Method::DELETE, &path, &alice.write_headers(), None)
        .await;
    refused.assert_problem(409, "last-login-method");
}

/// A link and a step-up belong to the session that asked, and an answer for one purpose is none for another.
#[tokio::test]
async fn an_answer_cannot_be_used_for_something_else() {
    let sso = Sso::new().await;
    let (_id, alice) = sso.linked("alice", Role::User, "alice").await;
    let bob = account(&sso.app, "bob", None, Role::User).await;
    let his = sso.app.session_for(bob.id);
    let claims = json!({"sub": "mallory", "auth_time": sso.provider.now()});
    let refused = async |path: &str, browser: &Browser, answer: &Value| {
        let problem = post(&sso.app, path, &browser.write_headers(), Some(answer))
            .await
            .problem(422, "validation-failed");
        assert_eq!(problem["errors"][0]["pointer"], "/code");
    };
    // Somebody else's session, and the same account in another session.
    let answer = sso.answer_for(LINK_OPTIONS, &his, &claims).await;
    refused(IDENTITIES, &alice, &answer).await;
    let answer = sso.answer_for(LINK_OPTIONS, &his, &claims).await;
    refused(IDENTITIES, &sso.app.session_for(bob.id), &answer).await;
    // A link as a step-up, a step-up as a link, a login as a link, and a link as a login.
    let answer = sso.answer_for(LINK_OPTIONS, &his, &claims).await;
    refused(STEP_UP, &his, &answer).await;
    let answer = sso.answer_for(STEP_UP_OPTIONS, &alice, &claims).await;
    refused(IDENTITIES, &alice, &answer).await;
    let begun = sso.begin().await;
    refused(
        IDENTITIES,
        &his,
        &sso.provider.log_in(&begun.address, &claims),
    )
    .await;
    let answer = sso.answer_for(LINK_OPTIONS, &his, &claims).await;
    is_refusal(&post(&sso.app, LOGIN, &begun.headers, Some(&answer)).await);
    assert_eq!(sso.app.db.identities(bob.id).unwrap(), []);
    let keys: Vec<String> = sso
        .rows("access.denied")
        .into_iter()
        .map(|(_, _, key)| key)
        .collect();
    assert!(
        keys.contains(&"link:provider_failed".to_owned()),
        "{keys:?}"
    );
    assert!(
        keys.contains(&"step_up:provider_failed".to_owned()),
        "{keys:?}"
    );
}

/// Alice goes to the provider, and Bob signs in in another tab before the browser comes back: nothing is linked
/// or confirmed for him, not even with his own account there, and what she began is over.
#[tokio::test]
async fn an_answer_does_nothing_for_whoever_signed_in_meanwhile() {
    let sso = Sso::new().await;
    let (_id, alice) = sso.linked("alice", Role::User, "alice").await;
    let carol = account(&sso.app, "carol", None, Role::User).await;
    let hers = sso.app.session_for(carol.id);
    let now = sso.provider.now();
    // Bob came from the provider, which did not say when he logged in there: his session is not fresh.
    let bob = sso
        .enters(&json!({"sub": "bob", "preferred_username": "bob"}))
        .await;
    let dave = account(&sso.app, "dave", None, Role::User).await;
    let his = sso.app.session_for(dave.id);
    for (options, path, starter, now_here, subject) in [
        (STEP_UP_OPTIONS, STEP_UP, &alice, &bob, "bob"),
        (LINK_OPTIONS, IDENTITIES, &hers, &his, "dave"),
    ] {
        let claims = json!({"sub": subject, "auth_time": now});
        let answer = sso.answer_for(options, starter, &claims).await;
        for browser in [now_here, starter] {
            post(&sso.app, path, &browser.write_headers(), Some(&answer))
                .await
                .assert_problem(422, "validation-failed");
        }
    }
    post(&sso.app, LINK_OPTIONS, &bob.write_headers(), None)
        .await
        .assert_problem(403, "step-up-required");
    for id in [carol.id, dave.id] {
        assert_eq!(sso.app.db.identities(id).unwrap(), []);
    }
    assert_eq!(sso.rows("identity.step_up"), []);
}

/// A step-up through the provider needs a new login there, by the same person.
#[tokio::test]
async fn a_step_up_needs_a_new_login_at_the_provider() {
    let sso = Sso::new().await;
    // An account that came from the provider and has no password.
    let alice = sso.enters(&json!({"preferred_username": "alice"})).await;
    let change = json!({"current_password": "x", "new_password": "a brand new passphrase"});
    // The provider did not say when she logged in there, so the session is not fresh.
    post(&sso.app, PASSWORD, &alice.write_headers(), Some(&change))
        .await
        .assert_problem(403, "step-up-required");
    let step_up = async |browser: &Browser, claims: Value| {
        let answer = sso.answer_for(STEP_UP_OPTIONS, browser, &claims).await;
        post(&sso.app, STEP_UP, &browser.write_headers(), Some(&answer)).await
    };
    let now = sso.provider.now();
    let unsaid = step_up(&alice, json!({})).await;
    unsaid.assert_problem(409, "provider-without-login-time");
    for claims in [
        json!({"auth_time": now - 3600}),
        json!({"sub": "somebody", "auth_time": now}),
    ] {
        step_up(&alice, claims)
            .await
            .assert_problem(422, "validation-failed");
    }
    let denied = sso.rows("access.denied").into_iter();
    let denied = denied.filter(|(_, _, key)| key == "step_up:provider_failed");
    assert_eq!(denied.count(), 1, "once a minute");
    let reply = post(&sso.app, STEP_UP_OPTIONS, &alice.write_headers(), None).await;
    let address = reply.json()["authorization_url"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(address.contains("&prompt=login&max_age=60"));
    let done = step_up(&alice, json!({"auth_time": now})).await;
    let alice = rotated(&alice, &done);
    // Fresh now: she may link and unlink; what comes next is about the link, not the session.
    post(&sso.app, LINK_OPTIONS, &alice.write_headers(), None)
        .await
        .assert_problem(409, "conflict");
    assert_eq!(sso.rows("identity.step_up").len(), 1);
    // Whoever is not linked has nothing to step up with.
    let bob = account(&sso.app, "bob", None, Role::User).await;
    let his = sso.app.session_for(bob.id);
    post(&sso.app, STEP_UP_OPTIONS, &his.write_headers(), None)
        .await
        .assert_problem(409, "conflict");
}

/// ADR 0077: whoever has no password here is the business of the provider; whoever has one needs a second factor here,
/// also after a login through the provider, whatever that says about it (`amr`, `acr`).
#[tokio::test]
async fn the_demand_for_a_second_factor_is_for_accounts_with_a_password() {
    let sso = Sso::new().await;
    let _linked = sso.linked("bob", Role::User, "bob").await;
    crate::required_factor::ask(&sso.app, "everybody");
    let tokens = async |browser: &Browser| {
        let headers = browser.read_headers();
        let reply = sso.app.call(Method::GET, "/api/v1/tokens", &headers, None);
        reply.await
    };
    for (claims, held) in [
        (json!({"preferred_username": "alice"}), false),
        (json!({"sub": "bob"}), true),
        (
            json!({"sub": "bob", "amr": ["pwd", "otp", "mfa"], "acr": "2"}),
            true,
        ),
    ] {
        let (_begun, reply) = sso.log_in(&claims).await;
        assert_eq!(reply.json()["second_factor_setup_required"], held);
        let answer = tokens(&browser_of(&sso.app, &reply).await).await;
        if held {
            answer.assert_problem(403, "second-factor-setup-required");
        } else {
            assert_eq!(answer.status, 200, "{}", answer.text());
        }
    }
}

/// ADR 0080: the provider is no way around the time that is over, and the answer says why. Nothing is counted as a guess.
#[tokio::test]
async fn a_login_through_the_provider_does_not_open_an_account_that_is_out_of_time() {
    let sso = Sso::new().await;
    let _linked = sso.linked("bob", Role::User, "bob").await;
    crate::required_factor::ask(&sso.app, "everybody");
    crate::required_factor::use_up_the_time(&sso.app, "root");
    let sessions = crate::factor_deadline::count(&sso.app, "SELECT COUNT(*) FROM sessions");
    for _again in 0..2 {
        let (_begun, reply) = sso.log_in(&json!({"sub": "bob"})).await;
        reply.assert_problem(403, "second-factor-overdue");
    }
    assert_eq!(
        crate::factor_deadline::count(&sso.app, "SELECT COUNT(*) FROM sessions"),
        sessions
    );
    assert_eq!(sso.rows("login.second_factor_overdue").len(), 1);
    // Somebody without a password here is the business of the provider.
    let (_begun, reply) = sso.log_in(&json!({"preferred_username": "alice"})).await;
    assert_eq!(reply.status, 200, "{}", reply.text());
}

/// Somebody else may still be logged in at the provider in this browser: a link needs a new login there, and says
/// whose account it was (#479).
#[tokio::test]
async fn a_link_needs_a_new_login_at_the_provider_and_names_the_account() {
    let sso = Sso::new().await;
    let alice = account(&sso.app, "alice", None, Role::User).await;
    let browser = sso.app.session_for(alice.id);
    let options = post(&sso.app, LINK_OPTIONS, &browser.write_headers(), None).await;
    let address = options.json()["authorization_url"].clone();
    assert!(
        address
            .as_str()
            .unwrap()
            .ends_with("&prompt=login&max_age=60"),
        "{address}"
    );
    // A login keeps the session there: nobody is asked twice.
    assert!(!sso.begin().await.address.contains("prompt="));
    let now = sso.provider.now();
    let old = json!({"sub": "mallory", "auth_time": now - 61});
    let refused = sso.finish_link(&browser, &old).await;
    let problem = refused.problem(422, "validation-failed");
    assert_eq!(problem["errors"][0]["pointer"], "/code");
    // A provider that does not say when is no guess of the person, however often it is tried.
    for _try in 0..25 {
        let unsaid = json!({"sub": "mallory", "preferred_username": "mallory"});
        let reply = sso.finish_link(&browser, &unsaid).await;
        let problem = reply.problem(409, "provider-without-login-time");
        assert!(problem["detail"].as_str().unwrap().contains("auth_time"));
    }
    assert_eq!(sso.app.db.identities(alice.id).unwrap(), []);
    assert_eq!(sso.rows("access.denied").len(), 1, "of the old login");
    assert!(sso.logged().contains("no_auth_time"));
    assert!(sso.logged().contains("not_fresh"));

    let named = json!({
        "sub": "alice", "auth_time": now - 60,
        "preferred_username": "canary-\u{202e}person", "email": "canary@example.com",
        "email_verified": true,
    });
    let reply = sso.finish_link(&browser, &named).await;
    assert_eq!(reply.status, 201, "{}", reply.text());
    assert_eq!(reply.json()["account_name"], "canary-\u{fffd}person");
    // Only this answer has it.
    let browser = browser_of(&sso.app, &reply).await;
    let headers = browser.read_headers();
    let list = sso.app.call(Method::GET, IDENTITIES, &headers, None).await;
    assert_eq!(list.json()["identities"].as_array().unwrap().len(), 1);
    assert!(!list.text().contains("canary"));
    assert!(!sso.logged().contains("canary"));

    // Without a name it is the address the provider has checked, and else nothing.
    for (subject, more, shown) in [
        (
            "bob",
            json!({"email_verified": true}),
            json!("b@example.com"),
        ),
        // A name that looks like none is none (#493).
        (
            "dora",
            json!({"email_verified": true, "preferred_username": "\u{3164}"}),
            json!("b@example.com"),
        ),
        ("carol", json!({}), Value::Null),
    ] {
        let user = account(&sso.app, subject, None, Role::User).await;
        let mut claims =
            json!({"sub": subject, "email": "b@example.com", "preferred_username": " "});
        for (name, value) in more.as_object().unwrap() {
            claims[name] = value.clone();
        }
        let reply = sso.link(&sso.app.session_for(user.id), &claims).await;
        assert_eq!(reply.status, 201, "{}", reply.text());
        assert_eq!(reply.json()["account_name"], shown);
    }
}

/// Whoever changes the issuer or turns single sign-on off learns beforehand how many accounts lose their login
/// (#479).
#[tokio::test]
async fn the_settings_say_who_loses_the_login() {
    let sso = Sso::new().await;
    let _alice = sso.enters(&json!({"preferred_username": "alice"})).await;
    let _bob = sso.linked("bob", Role::User, "bob").await;
    let lost = json!({"accounts": 2, "without_other_login": 1});
    let id = sso.admin.session.user.id;
    let write = async |method: Method, path: &str, settings: Option<&Value>| {
        let headers = sso.app.session_for(id).write_headers();
        let reply = sso.app.call(method, path, &headers, settings).await;
        assert_eq!(reply.status, 200, "{}", reply.text());
        reply.json()
    };
    let dry = format!("{SETTINGS}?dry_run=true");
    let mut settings = sso.settings();
    settings["name"] = json!("Another name");
    let same = write(Method::PUT, &dry, Some(&settings)).await;
    assert_eq!(same["result"], "updated");
    assert!(same.get("lost_logins").is_none());
    assert_eq!(write(Method::DELETE, &dry, None).await["lost_logins"], lost);
    settings["issuer"] = json!("https://id.example.org/");
    for path in [dry.as_str(), SETTINGS] {
        let moved = write(Method::PUT, path, Some(&settings)).await;
        assert_eq!(moved["lost_logins"], lost);
    }
}

/// Another issuer vouches for other people: the same subject there opens no account that was linked before.
#[tokio::test]
async fn another_issuer_opens_no_account_of_the_old_one() {
    let sso = Sso::new().await;
    let (id, alice) = sso.linked("alice", Role::Admin, "subject-1").await;
    let other = FakeProvider::start(Arc::clone(&sso.app.clock)).await;
    let mut settings = sso.settings();
    settings["issuer"] = json!(other.issuer);
    assert_eq!(sso.configure(&settings).await.status, 200);
    let begin = sso.begin().await;
    let answer = other.log_in(&begin.address, &json!({"preferred_username": "mallory"}));
    let reply = post(&sso.app, LOGIN, &begin.headers, Some(&answer)).await;
    let mallory = browser_of(&sso.app, &reply).await.session.user;
    assert_eq!(mallory.login, "mallory");
    assert_ne!(mallory.id, id);
    let list = sso
        .app
        .call(Method::GET, IDENTITIES, &alice.read_headers(), None)
        .await
        .json();
    assert_eq!(list["identities"][0]["usable"], false);
    // It is no way to step up either. Back at the old issuer everything is as it was.
    post(&sso.app, STEP_UP_OPTIONS, &alice.write_headers(), None)
        .await
        .assert_problem(409, "conflict");
    assert_eq!(sso.configure(&sso.settings()).await.status, 200);
    let again = sso.enters(&json!({})).await;
    assert_eq!(again.session.user.id, id);
}

/// Without the settings there is nothing, and the client learns so beforehand.
#[tokio::test]
async fn it_is_off_until_it_is_set_up() {
    let sso = Sso::new().await;
    let features = async || sso.app.get(FEATURES).await.json()["oidc"].clone();
    assert_eq!(features().await, "Login of the example");
    let begun = sso.begin().await;
    let answer = sso.provider.log_in(&begun.address, &json!({}));
    let id = sso.admin.session.user.id;
    let headers = sso.app.session_for(id).write_headers();
    let gone = sso.app.call(Method::DELETE, SETTINGS, &headers, None).await;
    assert_eq!(gone.status, 200, "{}", gone.text());
    assert_eq!(features().await, json!(null));
    let name = json!({"ticket": "0".repeat(64), "login": "alice"});
    for (path, headers, body) in [
        (OPTIONS, &begun.headers, None),
        (LOGIN, &begun.headers, Some(&answer)),
        (ACCOUNT, &begun.headers, Some(&name)),
        (LINK_OPTIONS, &headers, None),
        (IDENTITIES, &headers, Some(&answer)),
        (STEP_UP_OPTIONS, &headers, None),
        (STEP_UP, &headers, Some(&answer)),
    ] {
        post(&sso.app, path, headers, body)
            .await
            .assert_problem(409, "oidc-not-configured");
    }
    assert_eq!(sso.provider.asked("token/"), 0);
}

/// The client secret goes to the token endpoint and nowhere else, stored or referred to, also when things go
/// wrong. The code, the tokens and the subject stay out of the log too.
#[tokio::test]
async fn the_client_secret_comes_out_nowhere() {
    let sso = Sso::new().await;
    let mut texts = Vec::new();
    let mut settings = sso.settings();
    let claims = json!({"preferred_username": "alice", "sub": "canary-subject"});
    // A reference to nothing: nobody can log in, and the log names the variable.
    settings["client_secret"] = json!({"ref": "STUFFCLOUD_SECRET_MISSING"});
    assert_eq!(sso.configure(&settings).await.status, 200);
    let (_begun, reply) = sso.log_in(&claims).await;
    reply.assert_problem(503, "provider-unavailable");
    settings["client_secret"] = json!({"value": CLIENT_SECRET});
    let stored = sso.configure(&settings).await;
    assert_eq!(stored.status, 200, "{}", stored.text());
    texts.push(stored.text());
    let begun = sso.begin().await;
    let answer = sso.provider.log_in(&begun.address, &claims);
    let reply = post(&sso.app, LOGIN, &begun.headers, Some(&answer)).await;
    assert_eq!(reply.status, 200, "{}", reply.text());
    texts.push(format!("{:?} {}", reply.headers, reply.text()));
    // A provider that repeats what it was sent, as an error and as an answer.
    for status in [400, 500, 200] {
        let echo = Instead::Status(status, json!({"error": CLIENT_SECRET}).to_string());
        let _before = sso.provider.script().instead.insert("token/", echo);
        let (_begun, reply) = sso.log_in(&claims).await;
        texts.push(reply.text());
    }
    sso.provider.script().instead.clear();
    // Kept for another issuer: refused.
    let mut moved = settings.clone();
    moved["client_secret"] = json!({"stored": true});
    moved["issuer"] = json!("https://id.example.net");
    let refused = sso.configure(&moved).await;
    refused.assert_problem(409, "secret-needs-reentry");
    texts.push(refused.text());
    let headers = sso
        .app
        .session_for(sso.admin.session.user.id)
        .read_headers();
    for path in [SETTINGS, FEATURES, METRICS, "/api/v1/admin/audit?limit=200"] {
        let reply = sso.app.call(Method::GET, path, &headers, None).await;
        assert_eq!(reply.status, 200, "{path}");
        texts.push(reply.text());
    }
    texts.push(format!("{:?}", sso.app.db.audit_log().unwrap()));
    texts.push(format!("{:?}", sso.app.state));
    let log = sso.logged();
    assert!(log.contains("STUFFCLOUD_SECRET_MISSING"), "a control");
    let code = answer["code"].as_str().unwrap();
    for (what, secret) in [
        ("code", code),
        ("person", "canary-subject"),
        ("token", "eyJ"),
    ] {
        assert!(!log.contains(secret), "the log has the {what}");
    }
    texts.push(log);
    for (index, text) in texts.iter().enumerate() {
        assert!(!text.contains("canary-7b1e"), "text {index} has the secret");
    }
}

/// A stored secret that no key opens turns the login off, and says so in the features.
#[tokio::test]
async fn a_secret_that_does_not_open_turns_it_off() {
    let sso = Sso::new().await;
    let mut settings = sso.settings();
    settings["client_secret"] = json!({"value": CLIENT_SECRET});
    assert_eq!(sso.configure(&settings).await.status, 200);
    let _alice = sso.enters(&json!({"preferred_username": "alice"})).await;
    let app = sso.app.restarted(crate::common::vault(&[("k2", 2)]));
    let features = app.get(FEATURES).await.json();
    assert_eq!(features.get("oidc"), None);
}
