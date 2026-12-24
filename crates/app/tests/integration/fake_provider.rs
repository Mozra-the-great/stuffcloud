//! A sign-in provider on a socket of this machine, that can misbehave: discovery document, keys, and a
//! token endpoint that checks what the real ones check. Its keys are made at run time.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use axum::Router;
use axum::body::{Body, Bytes};
use axum::extract::{Request, State};
use axum::response::Response;
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use stuffcloud_app::state::Clock;

use crate::common::{APP_ORIGIN, SteppingClock};
use crate::provider::{CLIENT_ID, ISSUER, Key, b64, discovery, random, signed};

/// The client secret the provider knows. The setting refers to it or stores it.
pub(crate) const CLIENT_SECRET: &str = "canary-7b1e the+client&secret";

const ORIGIN: &str = "https://id.example.com";

/// What the provider says instead of the right answer.
#[derive(Debug, Clone)]
pub(crate) enum Instead {
    /// This status and body.
    Status(u16, String),
    /// A redirect to another path of the same server.
    Redirect,
    /// So many bytes.
    Huge(usize),
    /// Nothing for this long.
    Slow(Duration),
}

/// What the provider remembers of a login that went to it.
struct Granted {
    nonce: String,
    challenge: String,
    claims: Value,
}

pub(crate) struct Script {
    pub(crate) discovery: Value,
    pub(crate) key: Key,
    pub(crate) key_id: String,
    /// By the end of the path: `openid-configuration`, `jwks/`, `token/`.
    pub(crate) instead: HashMap<&'static str, Instead>,
    /// Makes the token from its claims in place of the right signature.
    pub(crate) forge: Option<fn(&Script, &str) -> String>,
    granted: HashMap<String, Granted>,
    /// Every request: method, path, `Authorization` and body.
    pub(crate) requests: Vec<(String, String, String, String)>,
}

#[derive(Clone)]
pub(crate) struct FakeProvider {
    pub(crate) issuer: String,
    clock: Arc<SteppingClock>,
    script: Arc<Mutex<Script>>,
}

impl FakeProvider {
    pub(crate) async fn start(clock: Arc<SteppingClock>) -> Self {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let origin = format!("http://localhost:{}", listener.local_addr().unwrap().port());
        let document = discovery().to_string().replace(ORIGIN, &origin);
        let fake = Self {
            issuer: ISSUER.replace(ORIGIN, &origin),
            clock,
            script: Arc::new(Mutex::new(Script {
                discovery: serde_json::from_str(&document).unwrap(),
                key: Key::es256(),
                key_id: "key-1".to_owned(),
                instead: HashMap::new(),
                forge: None,
                granted: HashMap::new(),
                requests: Vec::new(),
            })),
        };
        let router = Router::new().fallback(answer).with_state(fake.clone());
        let _server = tokio::spawn(async move { axum::serve(listener, router).await });
        fake
    }

    pub(crate) fn script(&self) -> MutexGuard<'_, Script> {
        self.script.lock().unwrap()
    }

    /// How many requests went to paths with this end.
    pub(crate) fn asked(&self, end: &str) -> usize {
        self.script()
            .requests
            .iter()
            .filter(|(_, path, _, _)| path.ends_with(end))
            .count()
    }

    /// Seconds since 1970 on the clock of the app.
    pub(crate) fn now(&self) -> i64 {
        self.clock.now_millis() / 1000
    }

    /// A person logs in to the provider at `address`: what the browser comes back with. `claims` are
    /// added to the token of the login, and replace what it says otherwise.
    pub(crate) fn log_in(&self, address: &str, claims: &Value) -> Value {
        let url = url::Url::parse(address).unwrap();
        let query: HashMap<String, String> = url.query_pairs().into_owned().collect();
        assert!(address.starts_with(&self.issuer.replace("stuffcloud/", "authorize/?")));
        assert_eq!(query["response_type"], "code");
        assert_eq!(query["client_id"], CLIENT_ID);
        assert_eq!(query["redirect_uri"], format!("{APP_ORIGIN}/login/oidc"));
        assert_eq!(query["scope"], "openid profile email");
        assert_eq!(query["code_challenge_method"], "S256");
        let code = b64(&random::<16>());
        let granted = Granted {
            nonce: query["nonce"].clone(),
            challenge: query["code_challenge"].clone(),
            claims: claims.clone(),
        };
        let _new = self.script().granted.insert(code.clone(), granted);
        json!({"state": query["state"], "code": code})
    }

    /// The answer of the token endpoint. A code works once, for the right client, address and verifier.
    fn exchange(&self, authorization: &str, body: &[u8]) -> (u16, String) {
        let form: HashMap<String, String> =
            url::form_urlencoded::parse(body).into_owned().collect();
        // Both halves are form-encoded.
        let pair = format!("{CLIENT_ID}:canary-7b1e+the%2Bclient%26secret");
        if authorization != format!("Basic {}", STANDARD.encode(pair)) {
            return (401, json!({"error": "invalid_client"}).to_string());
        }
        let now = self.now();
        let mut script = self.script();
        let granted = script.granted.remove(&form["code"]).filter(|granted| {
            b64(&Sha256::digest(form["code_verifier"].as_bytes())) == granted.challenge
                && form["redirect_uri"] == format!("{APP_ORIGIN}/login/oidc")
                && form["grant_type"] == "authorization_code"
        });
        let Some(granted) = granted else {
            return (400, json!({"error": "invalid_grant"}).to_string());
        };
        let mut claims = json!({
            "iss": self.issuer, "aud": CLIENT_ID, "nonce": granted.nonce,
            "iat": now, "exp": now + 300, "sub": "subject-1",
        });
        for (name, value) in granted.claims.as_object().unwrap() {
            claims[name] = value.clone();
        }
        let claims = claims.to_string();
        let token = match script.forge {
            Some(forge) => forge(&script, &claims),
            None => signed(&script.header(), &claims, &script.key),
        };
        let answer = json!({"access_token": "unused", "token_type": "Bearer", "id_token": token});
        (200, answer.to_string())
    }
}

impl Script {
    pub(crate) fn header(&self) -> Value {
        json!({"alg": self.key.algorithm(), "typ": "JWT", "kid": self.key_id})
    }
}

fn respond(status: u16, body: impl Into<Body>) -> Response {
    Response::builder()
        .status(status)
        .header("content-type", "application/json")
        .body(body.into())
        .unwrap()
}

async fn answer(State(fake): State<FakeProvider>, request: Request) -> Response {
    let (parts, body) = request.into_parts();
    let body: Bytes = axum::body::to_bytes(body, 65_536).await.unwrap();
    let path = parts.uri.path().to_owned();
    let authorization = parts
        .headers
        .get("authorization")
        .map_or("", |value| value.to_str().unwrap())
        .to_owned();
    let instead = {
        let mut script = fake.script();
        script.requests.push((
            parts.method.to_string(),
            path.clone(),
            authorization.clone(),
            String::from_utf8(body.to_vec()).unwrap(),
        ));
        script
            .instead
            .iter()
            .find(|(end, _)| path.ends_with(**end))
            .map(|(_, instead)| instead.clone())
    };
    match instead {
        Some(Instead::Status(status, body)) => return respond(status, body),
        Some(Instead::Redirect) => {
            return Response::builder()
                .status(302)
                .header("location", "/elsewhere")
                .body(Body::empty())
                .unwrap();
        }
        Some(Instead::Huge(bytes)) => return respond(200, vec![b' '; bytes]),
        Some(Instead::Slow(time)) => tokio::time::sleep(time).await,
        None => {}
    }
    if path.ends_with("openid-configuration") {
        respond(200, fake.script().discovery.to_string())
    } else if path.ends_with("jwks/") {
        let script = fake.script();
        let keys = json!({"keys": [script.key.jwk(&script.key_id)]});
        respond(200, keys.to_string())
    } else if path.ends_with("token/") {
        let (status, answer) = fake.exchange(&authorization, &body);
        respond(status, answer)
    } else {
        respond(404, "{}")
    }
}
