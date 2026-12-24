//! The checks of a provider's answers, against a software provider that can get everything wrong.

#![expect(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    reason = "test code: a panic is a failed test, and the generated times are small"
)]

mod provider;

use proptest::prelude::*;
use provider::{CLIENT_ID, ISSUER, Key, b64, discovery, random, signed};
use serde_json::{Value, json};
use stuffcloud_core::oidc::ProviderUrl;
use stuffcloud_core::secret::Secret;
use stuffcloud_core::token::Token;
use stuffcloud_oidc::{
    Authorization, ClientAuth, DiscoveryError, Exchange, Expected, Identity, KeySet,
    MAX_ID_TOKEN_LEN, MAX_KEYS, MAX_SUBJECT_LEN, Provider, Refusal, SKEW_MS, authorization_url,
    id_token, token_error, token_request, verify,
};
use url::Url;

/// When the login of the tests began, and when its answer is checked, in seconds.
const STARTED: i64 = 1_800_000_000;
const NOW: i64 = STARTED + 30;

fn issuer() -> ProviderUrl {
    ProviderUrl::parse(ISSUER).unwrap()
}

fn key_set(keys: &[Value]) -> KeySet {
    KeySet::read(json!({ "keys": keys }).to_string().as_bytes()).unwrap()
}

/// One login at the provider and what we expect of it.
struct Login {
    key: Key,
    header: Value,
    claims: Value,
    nonce: Token,
    reauthenticate: bool,
    groups_claim: Option<&'static str>,
}

impl Login {
    fn new() -> Self {
        let nonce = Token::from_bytes(random());
        let key = Key::es256();
        Self {
            header: json!({"alg": key.algorithm(), "kid": "a", "typ": "JWT"}),
            claims: json!({
                "iss": ISSUER, "sub": "5f3c", "aud": CLIENT_ID, "nonce": nonce.to_hex(),
                "exp": NOW + 300, "iat": NOW,
            }),
            key,
            nonce,
            reauthenticate: false,
            groups_claim: Some("groups"),
        }
    }

    /// A login whose claim `name` is `value`; `null` takes the claim away.
    fn with(name: &str, value: Value) -> Self {
        let mut login = Self::new();
        login.set(name, value);
        login
    }

    fn set(&mut self, name: &str, value: Value) {
        let claims = self.claims.as_object_mut().unwrap();
        if value.is_null() {
            let _gone = claims.remove(name);
        } else {
            let _old = claims.insert(name.to_owned(), value);
        }
    }

    fn keys(&self) -> KeySet {
        key_set(&[self.key.jwk("a")])
    }

    fn token(&self) -> String {
        signed(&self.header, &self.claims.to_string(), &self.key)
    }

    fn check(&self, token: &str, keys: &KeySet) -> Result<Identity, Refusal> {
        verify(
            token,
            keys,
            &Expected {
                issuer: &issuer(),
                client_id: CLIENT_ID,
                nonce: &self.nonce,
                started_at: STARTED * 1000,
                now: NOW * 1000,
                reauthenticate: self.reauthenticate,
                groups_claim: self.groups_claim,
            },
        )
    }

    fn verdict(&self) -> Result<Identity, Refusal> {
        self.check(&self.token(), &self.keys())
    }
}

fn refused(login: &Login) -> Refusal {
    login.verdict().expect_err("the token was accepted")
}

fn accepted(login: &Login) -> Identity {
    login.verdict().expect("the token was refused")
}

#[test]
fn a_right_answer_says_who_it_is() {
    for key in [Key::es256(), Key::rs256()] {
        let mut login = Login::new();
        login.header["alg"] = json!(key.algorithm());
        login.key = key;
        let identity = accepted(&login);
        assert_eq!(identity.subject, "5f3c");
        assert_eq!(identity.authenticated_at, None);
        assert_eq!(identity.username, None);
        assert_eq!(identity.email, None);
        assert_eq!(identity.groups, Vec::<String>::new());
        assert_eq!(format!("{identity:?}"), "Identity { .. }");
    }
}

#[test]
fn a_signature_of_a_foreign_key_is_refused() {
    let login = Login::new();
    let foreign = signed(&login.header, &login.claims.to_string(), &Key::es256());
    assert_eq!(
        login.check(&foreign, &login.keys()).err(),
        Some(Refusal::Signature)
    );
}

#[test]
fn every_changed_part_breaks_the_signature() {
    let login = Login::new();
    let token = login.token();
    let parts: Vec<&str> = token.split('.').collect();
    let mut other = login.claims.clone();
    other["sub"] = json!("somebody-else");
    let other = b64(other.to_string().as_bytes());
    let header = b64(br#"{"alg":"ES256","kid":"a"}"#);
    for changed in [
        format!("{}.{other}.{}", parts[0], parts[2]),
        format!("{header}.{}.{}", parts[1], parts[2]),
        format!("{}.{}.", parts[0], parts[1]),
        format!("{}.{}.{}", parts[0], parts[1], b64(&[0; 64])),
    ] {
        assert_eq!(
            login.check(&changed, &login.keys()).err(),
            Some(Refusal::Signature)
        );
    }
}

#[test]
fn no_signature_and_shared_secrets_are_refused() {
    let login = Login::new();
    let claims = b64(login.claims.to_string().as_bytes());
    for algorithm in [
        "none", "None", "HS256", "RS1", "ES384", "PS256", "EdDSA", "",
    ] {
        let header = b64(json!({"alg": algorithm, "kid": "a"}).to_string().as_bytes());
        for signature in [String::new(), b64(&random::<32>())] {
            assert_eq!(
                login
                    .check(&format!("{header}.{claims}.{signature}"), &login.keys())
                    .err(),
                Some(Refusal::Algorithm),
                "{algorithm}"
            );
        }
    }
}

/// The classic confusion: an HMAC whose secret is the public key everybody knows.
#[test]
fn an_hmac_with_the_public_key_is_refused() {
    use jsonwebtoken::{Algorithm, EncodingKey, Header, encode};
    let login = Login::new();
    let key = Key::rs256();
    let jwk = key.jwk("a");
    let public = jwk["n"].as_str().unwrap();
    let mut header = Header::new(Algorithm::HS256);
    header.kid = Some("a".to_owned());
    let forged = encode(
        &header,
        &login.claims,
        &EncodingKey::from_secret(public.as_bytes()).unwrap(),
    )
    .unwrap();
    assert_eq!(
        login.check(&forged, &key_set(&[jwk])).err(),
        Some(Refusal::Algorithm)
    );
}

#[test]
fn the_form_of_a_token() {
    let login = Login::new();
    let claims = b64(login.claims.to_string().as_bytes());
    let header = b64(login.header.to_string().as_bytes());
    for bad in [
        String::new(),
        "a".to_owned(),
        format!("{header}.{claims}"),
        format!("{header}.{claims}.a.b"),
        format!("{header}=.{claims}.a"),
        format!("{}.{claims}.a", b64(b"[]")),
        format!("{}.{claims}.a", b64(b"{}")),
        format!("{}.{claims}.a", b64(br#"{"alg":1}"#)),
        format!("{}.{claims}.a", b64(br#"{"alg":"none","alg":"ES256"}"#)),
    ] {
        assert_eq!(
            login.check(&bad, &login.keys()).err(),
            Some(Refusal::Malformed),
            "{bad}"
        );
    }
}

#[test]
fn members_of_the_header() {
    let with = |name: &str, value: Value| {
        let mut login = Login::new();
        login.header[name] = value;
        login
    };
    for good in [json!("jwt"), json!("JWT")] {
        let _identity = accepted(&with("typ", good));
    }
    // Members we do not know say nothing, and a key in the token itself is never read.
    let _identity = accepted(&with("jku", json!("https://example.net/jwks")));
    for (name, value) in [
        ("typ", json!("at+jwt")),
        ("typ", json!("logout+jwt")),
        ("typ", json!(1)),
        ("crit", json!(["b64"])),
        ("crit", json!([])),
        ("kid", json!(1)),
    ] {
        assert_eq!(refused(&with(name, value)), Refusal::Malformed, "{name}");
    }
    let mut understood = with("crit", json!(["b64"]));
    understood.header["b64"] = json!(true);
    assert_eq!(refused(&understood), Refusal::Malformed);
}

#[test]
fn the_longest_token() {
    let mut login = Login::with("pad", json!(""));
    let rest = login.token().len();
    // Three bytes of a claim are four of the token.
    let pad = (MAX_ID_TOKEN_LEN - rest) / 4 * 3;
    login.set("pad", json!("a".repeat(pad)));
    let fits = login.token();
    assert!((MAX_ID_TOKEN_LEN - 3..=MAX_ID_TOKEN_LEN).contains(&fits.len()));
    assert!(login.check(&fits, &login.keys()).is_ok());
    login.set("pad", json!("a".repeat(pad + 3)));
    assert_eq!(refused(&login), Refusal::Malformed);
    // The answer of the token endpoint has the same limit.
    for (length, fits) in [(MAX_ID_TOKEN_LEN, true), (MAX_ID_TOKEN_LEN + 1, false)] {
        let answer = json!({"id_token": "a".repeat(length)}).to_string();
        assert_eq!(id_token(answer.as_bytes()).is_some(), fits);
    }
}

#[test]
fn the_key_is_the_one_the_token_names() {
    let mut login = Login::new();
    let token = login.token();
    let (own, other) = (login.key.jwk("a"), Key::es256().jwk("b"));
    assert!(
        login
            .check(&token, &key_set(&[other.clone(), own.clone()]))
            .is_ok()
    );
    // Unknown, of the other algorithm, and twice the same id.
    let named = |keys: &[Value]| login.check(&token, &key_set(keys)).err();
    assert_eq!(named(&[]), Some(Refusal::UnknownKey));
    assert_eq!(named(&[login.key.jwk("b")]), Some(Refusal::UnknownKey));
    assert_eq!(named(&[Key::rs256().jwk("a")]), Some(Refusal::UnknownKey));
    assert_eq!(
        named(&[own.clone(), Key::es256().jwk("a")]),
        Some(Refusal::UnknownKey)
    );
    let mut without_id = own.clone();
    let _id = without_id.as_object_mut().unwrap().remove("kid");
    assert_eq!(named(&[without_id.clone()]), Some(Refusal::UnknownKey));

    // Without a key id there must be no choice.
    login.header = json!({"alg": "ES256"});
    let token = login.token();
    for keys in [
        vec![own.clone()],
        vec![without_id],
        vec![own.clone(), Key::rs256().jwk("b")],
    ] {
        assert!(login.check(&token, &key_set(&keys)).is_ok());
    }
    assert_eq!(
        login.check(&token, &key_set(&[own, other])).err(),
        Some(Refusal::UnknownKey)
    );
}

#[test]
fn keys_that_are_not_for_us_are_left_out() {
    let good = Key::es256().jwk("a");
    let rsa = Key::rs256().jwk("a");
    let with = |key: &Value, name: &str, value: Value| {
        let mut key = key.clone();
        key[name] = value;
        key
    };
    let modulus = |bytes: usize, first: u8| {
        let mut n = vec![1; bytes];
        n[0] = first;
        json!(b64(&n))
    };
    let mut plain = good.clone();
    for name in ["alg", "use", "kid"] {
        let _gone = plain.as_object_mut().unwrap().remove(name);
    }
    for usable in [
        good.clone(),
        plain,
        rsa.clone(),
        with(&good, "key_ops", json!(["sign", "verify"])),
        with(&good, "x5c", json!(["ignored"])),
        with(&rsa, "n", modulus(256, 0x80)),
        with(&rsa, "n", modulus(512, 0xff)),
    ] {
        assert_eq!(key_set(&[usable]).len(), 1);
    }
    for unusable in [
        json!({"kty": "oct", "k": "AAAA", "kid": "a"}),
        json!({"kid": "a"}),
        with(&good, "kty", json!("OKP")),
        with(&good, "crv", json!("P-384")),
        with(&good, "alg", json!("ES384")),
        with(&good, "alg", json!(1)),
        with(&good, "use", json!("enc")),
        with(&good, "key_ops", json!(["sign"])),
        with(&good, "key_ops", json!("verify")),
        with(&good, "kid", json!(1)),
        with(&good, "x", json!(b64(&[1; 31]))),
        with(&good, "y", json!(b64(&[1; 33]))),
        with(&good, "x", json!("***")),
        with(&rsa, "alg", json!("PS256")),
        with(&rsa, "e", json!(b64(&[3]))),
        with(&rsa, "e", Value::Null),
        with(&rsa, "n", modulus(255, 0xff)),
        with(&rsa, "n", modulus(256, 0x7f)),
        with(&rsa, "n", modulus(513, 0xff)),
        with(&rsa, "n", json!("")),
        json!("no object"),
    ] {
        // The good key next to it stays.
        assert_eq!(key_set(&[unusable.clone(), good.clone()]).len(), 1);
        assert!(key_set(&[unusable]).is_empty());
    }
    assert!(!key_set(&[good]).is_empty());
}

#[test]
fn a_key_that_is_no_point_checks_nothing() {
    let login = Login::new();
    let mut key = login.key.jwk("a");
    key["y"] = json!(b64(&[1; 32]));
    assert_eq!(
        login.check(&login.token(), &key_set(&[key])).err(),
        Some(Refusal::Signature)
    );
}

#[test]
fn key_sets() {
    for bad in ["", "[]", "{}", r#"{"keys":{}}"#, r#"{"keys":[],"keys":[]}"#] {
        assert!(KeySet::read(bad.as_bytes()).is_none(), "{bad}");
    }
    let keys: Vec<Value> = (0..=MAX_KEYS)
        .map(|n| Key::es256().jwk(&n.to_string()))
        .collect();
    assert_eq!(key_set(&keys).len(), MAX_KEYS);
}

#[test]
fn the_issuer_is_compared_letter_by_letter() {
    for bad in [
        json!("https://id.example.com/application/o/stuffcloud"),
        json!("https://ID.example.com/application/o/stuffcloud/"),
        json!("https://id.example.net/application/o/stuffcloud/"),
        json!([ISSUER]),
        Value::Null,
    ] {
        assert_eq!(refused(&Login::with("iss", bad)), Refusal::Issuer);
    }
}

#[test]
fn the_token_is_for_us_alone() {
    let _identity = accepted(&Login::with("aud", json!([CLIENT_ID])));
    let _identity = accepted(&Login::with("azp", json!(CLIENT_ID)));
    for (name, value) in [
        ("aud", json!("another")),
        ("aud", json!(["another"])),
        ("aud", json!([CLIENT_ID, "another"])),
        ("aud", json!([])),
        ("aud", json!({"a": CLIENT_ID})),
        ("aud", Value::Null),
        ("azp", json!("another")),
        ("azp", json!([CLIENT_ID])),
    ] {
        assert_eq!(refused(&Login::with(name, value)), Refusal::Audience);
    }
}

#[test]
fn the_nonce_is_the_one_of_this_login() {
    let other = Token::from_bytes(random()).to_hex();
    for bad in [json!(other), json!(""), json!(1), Value::Null] {
        assert_eq!(refused(&Login::with("nonce", bad)), Refusal::Nonce);
    }
}

#[test]
fn times_have_a_minute_of_skew_and_no_more() {
    let skew = SKEW_MS / 1000;
    assert_eq!(skew, 60);
    for (name, value) in [
        ("exp", NOW - skew + 1),
        ("iat", STARTED - skew),
        ("iat", NOW + skew),
        ("nbf", NOW + skew),
        ("nbf", 0),
        ("auth_time", NOW + skew),
        ("auth_time", 0),
        ("exp", i64::MAX),
    ] {
        let _identity = accepted(&Login::with(name, json!(value)));
    }
    for (name, value, refusal) in [
        ("exp", NOW - skew, Refusal::Expired),
        ("exp", i64::MIN, Refusal::Expired),
        ("iat", STARTED - skew - 1, Refusal::IssuedAt),
        ("iat", NOW + skew + 1, Refusal::IssuedAt),
        ("nbf", NOW + skew + 1, Refusal::IssuedAt),
        ("auth_time", NOW + skew + 1, Refusal::IssuedAt),
    ] {
        assert_eq!(refused(&Login::with(name, json!(value))), refusal, "{name}");
    }
    for name in ["exp", "iat", "nbf", "auth_time"] {
        for bad in [json!("1800000000"), json!(1.5), json!(u64::MAX)] {
            assert_eq!(refused(&Login::with(name, bad)), Refusal::Malformed);
        }
    }
    for name in ["exp", "iat"] {
        assert_eq!(
            refused(&Login::with(name, Value::Null)),
            Refusal::Malformed,
            "{name}"
        );
    }
}

#[test]
fn a_new_proof_is_from_this_login() {
    let again = |auth_time: Value| {
        let mut login = Login::with("auth_time", auth_time);
        login.reauthenticate = true;
        login
    };
    let mut unsaid = Login::new();
    unsaid.reauthenticate = true;
    assert_eq!(refused(&unsaid), Refusal::NoAuthTime);
    assert_eq!(refused(&again(json!(STARTED - 61))), Refusal::NotFresh);
    for (said, taken) in [
        (STARTED - 60, STARTED - 60),
        (NOW, NOW),
        // Never later than now, or it would count for longer.
        (NOW + 60, NOW),
    ] {
        assert_eq!(
            accepted(&again(json!(said))).authenticated_at,
            Some(taken * 1000)
        );
    }
}

#[test]
fn subjects() {
    let longest = "a".repeat(MAX_SUBJECT_LEN);
    assert_eq!(
        accepted(&Login::with("sub", json!(longest))).subject,
        longest
    );
    for bad in [
        json!(""),
        json!("a".repeat(MAX_SUBJECT_LEN + 1)),
        json!("a b"),
        json!("a\u{0}"),
        json!("\u{e4}"),
        json!(7),
        Value::Null,
    ] {
        assert_eq!(refused(&Login::with("sub", bad)), Refusal::Subject);
    }
}

#[test]
fn an_address_counts_only_when_the_provider_checked_it() {
    let email = |address: &str, checked: Value| {
        let mut login = Login::with("email", json!(address));
        login.set("email_verified", checked);
        accepted(&login)
            .email
            .map(|email| email.as_str().to_owned())
    };
    assert_eq!(
        email("Anna@Example.com", json!(true)).as_deref(),
        Some("anna@example.com")
    );
    for unchecked in [json!(false), json!("true"), json!(1), Value::Null] {
        assert_eq!(email("anna@example.com", unchecked), None);
    }
    assert_eq!(email("no address", json!(true)), None);
}

#[test]
fn what_the_provider_calls_a_person() {
    let name = |value: Value| accepted(&Login::with("preferred_username", value)).username;
    assert_eq!(name(json!("Anna")).as_deref(), Some("Anna"));
    assert_eq!(name(json!("a".repeat(320))), Some("a".repeat(320)));
    assert_eq!(name(json!("a".repeat(321))), None);
    assert_eq!(name(json!(1)), None);
}

#[test]
fn groups_come_from_the_named_claim() {
    let groups = |value: Value| Login::with("groups", value).verdict().map(|who| who.groups);
    assert_eq!(groups(json!(["b", "a"])), Ok(vec!["b".into(), "a".into()]));
    assert_eq!(groups(json!("a")), Ok(vec!["a".into()]));
    assert_eq!(groups(json!([])), Ok(Vec::new()));
    let mut null = Login::new();
    null.claims["groups"] = Value::Null;
    assert_eq!(accepted(&null).groups, Vec::<String>::new());
    for bad in [json!(1), json!({"a": 1}), json!(["a", 1])] {
        assert_eq!(groups(bad), Err(Refusal::Groups));
    }
    let mut unread = Login::with("groups", json!(1));
    unread.groups_claim = None;
    assert_eq!(accepted(&unread).groups, Vec::<String>::new());
}

#[test]
fn refusals_have_names() {
    let names = [
        (Refusal::Malformed, "malformed"),
        (Refusal::Algorithm, "algorithm"),
        (Refusal::UnknownKey, "unknown_key"),
        (Refusal::Signature, "signature"),
        (Refusal::Issuer, "issuer"),
        (Refusal::Audience, "audience"),
        (Refusal::Nonce, "nonce"),
        (Refusal::Expired, "expired"),
        (Refusal::IssuedAt, "issued_at"),
        (Refusal::Subject, "subject"),
        (Refusal::NotFresh, "not_fresh"),
        (Refusal::NoAuthTime, "no_auth_time"),
        (Refusal::Groups, "groups"),
    ];
    for (refusal, name) in names {
        assert_eq!(refusal.code(), name);
        assert_eq!(
            refusal.to_string(),
            format!("the ID token was refused: {name}")
        );
    }
}

fn read(document: &Value) -> Result<Provider, DiscoveryError> {
    Provider::read(document.to_string().as_bytes(), &issuer())
}

/// The discovery document with another value at `name`; `null` takes the member away.
fn described(name: &str, value: Value) -> Result<Provider, DiscoveryError> {
    let mut document = discovery();
    if value.is_null() {
        let _gone = document.as_object_mut().unwrap().remove(name);
    } else {
        document[name] = value;
    }
    read(&document)
}

#[test]
fn a_provider_describes_itself() {
    let provider = read(&discovery()).unwrap();
    assert_eq!(provider.issuer, issuer());
    assert_eq!(
        provider.authorization_endpoint.as_str(),
        "https://id.example.com/application/o/authorize/"
    );
    assert_eq!(
        provider.token_endpoint.as_str(),
        "https://id.example.com/application/o/token/"
    );
    assert_eq!(
        provider.jwks_uri.as_str(),
        "https://id.example.com/application/o/stuffcloud/jwks/"
    );
    assert_eq!(provider.client_auth, ClientAuth::Basic);
    assert!(!provider.names_issuer);
    let named = described(
        "authorization_response_iss_parameter_supported",
        json!(true),
    );
    assert!(named.unwrap().names_issuer);
}

#[test]
fn a_provider_that_cannot_be_used() {
    for bad in ["", "[]", "<html>", r#"{"issuer":"a","issuer":"b"}"#] {
        assert_eq!(
            Provider::read(bad.as_bytes(), &issuer()),
            Err(DiscoveryError::Malformed)
        );
    }
    for bad in [
        json!("https://id.example.com/application/o/stuffcloud"),
        Value::Null,
    ] {
        assert_eq!(described("issuer", bad), Err(DiscoveryError::Issuer));
    }
    for name in ["authorization_endpoint", "token_endpoint", "jwks_uri"] {
        for bad in [
            json!("https://example.net/a"),
            json!("https://id.example.com:8443/a"),
            json!("http://id.example.com/a"),
            json!("https://id.example.com/a?b"),
            json!("/a"),
            json!(1),
            Value::Null,
        ] {
            assert_eq!(described(name, bad), Err(DiscoveryError::Endpoint(name)));
        }
    }
    for (name, values, error) in [
        (
            "response_types_supported",
            vec![json!(["id_token"]), Value::Null],
            DiscoveryError::Flow,
        ),
        (
            "code_challenge_methods_supported",
            vec![json!(["plain"]), json!([])],
            DiscoveryError::Pkce,
        ),
        (
            "id_token_signing_alg_values_supported",
            vec![json!(["HS256", "none"]), Value::Null],
            DiscoveryError::Algorithm,
        ),
        (
            "token_endpoint_auth_methods_supported",
            vec![json!(["private_key_jwt"])],
            DiscoveryError::ClientAuth,
        ),
    ] {
        for value in values {
            assert_eq!(described(name, value), Err(error));
        }
    }
    assert!(described("code_challenge_methods_supported", Value::Null).is_ok());
    assert!(described("id_token_signing_alg_values_supported", json!(["ES256"])).is_ok());
}

#[test]
fn how_the_client_proves_itself() {
    let method = |value: Value| {
        described("token_endpoint_auth_methods_supported", value)
            .unwrap()
            .client_auth
    };
    assert_eq!(method(Value::Null), ClientAuth::Basic);
    assert_eq!(method(json!(["client_secret_basic"])), ClientAuth::Basic);
    assert_eq!(method(json!(["client_secret_post"])), ClientAuth::Post);
}

#[test]
fn what_is_wrong_with_a_provider_reads_as_a_sentence() {
    for (error, text) in [
        (
            DiscoveryError::Malformed,
            "the discovery document is not one JSON object",
        ),
        (
            DiscoveryError::Issuer,
            "the discovery document names another issuer (it has to be the same letter by letter)",
        ),
        (
            DiscoveryError::Endpoint("jwks_uri"),
            "jwks_uri is missing or not on the origin of the issuer",
        ),
        (
            DiscoveryError::Flow,
            "the provider does not offer the authorization code flow",
        ),
        (
            DiscoveryError::Pkce,
            "the provider does not offer PKCE with S256",
        ),
        (
            DiscoveryError::Algorithm,
            "the provider signs ID tokens with neither RS256 nor ES256",
        ),
        (
            DiscoveryError::ClientAuth,
            "the provider takes the client secret neither as client_secret_basic nor as client_secret_post",
        ),
    ] {
        assert_eq!(error.to_string(), text);
    }
}

#[test]
fn the_browser_is_sent_to_the_provider() {
    let provider = read(&discovery()).unwrap();
    let [state, nonce, verifier] = [(); 3].map(|()| Token::from_bytes(random()));
    let scopes = ["profile".to_owned(), "email".to_owned()];
    let mut login = Authorization {
        client_id: "a&b",
        redirect_uri: "https://app.example.com/login/oidc",
        scopes: &scopes,
        state: &state,
        nonce: &nonce,
        verifier: &verifier,
        reauthenticate: false,
    };
    let pairs = |login: &Authorization<'_>| -> Vec<(String, String)> {
        let url = Url::parse(&authorization_url(&provider, login)).unwrap();
        assert!(
            url.as_str()
                .starts_with("https://id.example.com/application/o/authorize/?")
        );
        url.query_pairs().into_owned().collect()
    };
    let sent = pairs(&login);
    let names: Vec<&str> = sent.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(
        names,
        [
            "response_type",
            "client_id",
            "redirect_uri",
            "scope",
            "state",
            "nonce",
            "code_challenge",
            "code_challenge_method"
        ]
    );
    let (state, nonce) = (state.to_hex(), nonce.to_hex());
    let values: Vec<&str> = sent.iter().map(|(_, value)| value.as_str()).collect();
    assert_eq!(
        values[..6],
        [
            "code",
            "a&b",
            "https://app.example.com/login/oidc",
            "openid profile email",
            &state,
            &nonce
        ]
    );
    // The verifier itself stays here.
    assert_eq!(values[6].len(), 43);
    assert_eq!(values[7], "S256");
    assert!(!authorization_url(&provider, &login).contains(&verifier.to_hex()));
    login.reauthenticate = true;
    let again = pairs(&login);
    assert_eq!(
        again[8..],
        [
            ("prompt".to_owned(), "login".to_owned()),
            ("max_age".to_owned(), "60".to_owned())
        ]
    );
}

#[test]
fn a_code_is_exchanged() {
    let verifier = Token::from_bytes(random());
    let secret = Secret::new("s:e c&r".to_owned());
    let form = |auth: ClientAuth, client_secret: Option<&Secret>| {
        let provider = Provider {
            client_auth: auth,
            ..read(&discovery()).unwrap()
        };
        let request = token_request(
            &provider,
            &Exchange {
                client_id: "a:b",
                client_secret,
                redirect_uri: "https://app.example.com/login/oidc",
                code: "c&d",
                verifier: &verifier,
            },
        );
        assert!(!format!("{request:?}").contains("c%26d"));
        let pairs: Vec<(String, String)> =
            url::form_urlencoded::parse(request.body.expose().as_bytes())
                .into_owned()
                .collect();
        let header = request
            .authorization
            .map(|header| header.expose().to_owned());
        (pairs, header)
    };
    let pair = |name: &str, value: &str| (name.to_owned(), value.to_owned());
    let common = vec![
        pair("grant_type", "authorization_code"),
        pair("code", "c&d"),
        pair("redirect_uri", "https://app.example.com/login/oidc"),
        pair("code_verifier", &verifier.to_hex()),
    ];
    // base64 of `a%3Ab:s%3Ae+c%26r`
    let basic = Some("Basic YSUzQWI6cyUzQWUrYyUyNnI=".to_owned());
    assert_eq!(
        form(ClientAuth::Basic, Some(&secret)),
        (common.clone(), basic)
    );
    let mut public = common;
    public.push(pair("client_id", "a:b"));
    for auth in [ClientAuth::Basic, ClientAuth::Post] {
        assert_eq!(form(auth, None), (public.clone(), None));
    }
    public.push(pair("client_secret", "s:e c&r"));
    assert_eq!(form(ClientAuth::Post, Some(&secret)), (public, None));
}

#[test]
fn the_answer_of_the_token_endpoint() {
    let answer = br#"{"access_token":"x","token_type":"Bearer","id_token":"a.b.c"}"#;
    assert_eq!(
        id_token(answer).map(|token| token.expose().to_owned()),
        Some("a.b.c".to_owned())
    );
    for bad in ["", "[]", "{}", r#"{"id_token":1}"#] {
        assert!(id_token(bad.as_bytes()).is_none(), "{bad}");
    }
    for known in [
        "invalid_request",
        "invalid_client",
        "invalid_grant",
        "unauthorized_client",
        "unsupported_grant_type",
        "invalid_scope",
    ] {
        assert_eq!(
            token_error(json!({ "error": known }).to_string().as_bytes()),
            known
        );
    }
    for other in ["", "{}", r#"{"error":"<script>"}"#, r#"{"error":1}"#] {
        assert_eq!(token_error(other.as_bytes()), "other");
    }
}

proptest! {
    /// Without the key nothing passes, whatever the header and the claims say.
    #[test]
    fn no_token_without_the_key(
        algorithm in prop_oneof![Just("ES256"), Just("RS256"), Just("none"), Just("HS256")],
        id in prop_oneof![Just(None), Just(Some("a")), Just(Some("b"))],
        signature in prop::collection::vec(any::<u8>(), 0..300),
    ) {
        let login = Login::new();
        let mut header = json!({"alg": algorithm});
        if let Some(id) = id {
            header["kid"] = json!(id);
        }
        let token = format!(
            "{}.{}.{}",
            b64(header.to_string().as_bytes()),
            b64(login.claims.to_string().as_bytes()),
            b64(&signature)
        );
        prop_assert!(login.check(&token, &login.keys()).is_err());
    }

    /// Any text at all: no panic, and nobody logs in.
    #[test]
    fn any_text_is_refused(text in "[a-zA-Z0-9_.=-]{0,200}") {
        let login = Login::new();
        prop_assert!(login.check(&text, &login.keys()).is_err());
    }

    /// A signed token passes exactly when its times are right.
    #[test]
    fn times_decide(exp in -200_i64..200, iat in -200_i64..200) {
        let mut login = Login::with("exp", json!(NOW + exp));
        login.set("iat", json!(NOW + iat));
        let right = exp > -60 && (-90..=60).contains(&iat);
        prop_assert_eq!(login.verdict().is_ok(), right);
    }

    /// What reads as a provider sends everything to the origin of the issuer.
    #[test]
    fn endpoints_stay_on_the_origin(
        address in "(https?|ftp)://(id\\.example\\.com|example\\.net)(:[0-9]{1,4})?(/[a-z.%?#@]{0,6}){0,3}"
    ) {
        if let Ok(provider) = described("token_endpoint", json!(address)) {
            let url = Url::parse(provider.token_endpoint.as_str()).unwrap();
            prop_assert_eq!(url.origin(), Url::parse(ISSUER).unwrap().origin());
            prop_assert_eq!(url.as_str(), if url.path() == "/" && !address.ends_with('/') {
                format!("{address}/")
            } else {
                address
            });
        }
    }
}
