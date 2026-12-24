//! Feeds arbitrary bytes to everything that reads what an OpenID provider says and what an operator
//! says about it (`stuffcloud_core::oidc`, `stuffcloud_oidc`). The first byte chooses the reader; the
//! claims are signed here with a key made at start, so the reader behind the signature is reached.
//! Fails on a panic and when a verdict breaks a rule:
//!
//! - accepted settings are valid and survive their canonical form, which shows no typed secret;
//! - an accepted provider names the configured issuer and keeps every endpoint on its origin;
//! - an accepted token has the issuer, the audience and the nonce of this login and its times are right;
//! - what is shown of a name is short and hides nothing;
//! - without the signature nothing is accepted;
//! - an accepted answer that a browser brought back is short and printable.
#![no_main]

use std::sync::LazyLock;

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use libfuzzer_sys::fuzz_target;
use p256::ecdsa::signature::Signer as _;
use p256::ecdsa::{Signature, SigningKey};
use serde_json::{Value, json};
use stuffcloud_core::account::Login;
use stuffcloud_core::body::{Writable, canonical, parse_action, parse_writable};
use stuffcloud_core::hidden_char::is_hidden_char;
use stuffcloud_core::oidc::{MAX_SHOWN_NAME_CHARS, Oidc, ProviderUrl, login_name, shown_name};
use stuffcloud_core::oidc_login::{MAX_CODE_LEN, ProviderAccountRequest, ProviderAnswer};
use stuffcloud_core::secret::SecretField;
use stuffcloud_core::token::Token;
use stuffcloud_oidc::{
    Expected, KeySet, MAX_KEYS, MAX_SUBJECT_LEN, Provider, id_token, token_error, verify,
};

const ISSUER: &str = "https://id.example.com/";
const CLIENT_ID: &str = "stuffcloud";
/// Now and the start of the login of the seeds, in seconds.
const NOW: i64 = 1_800_000_000;
/// The nonce of the seeds: 32 times `42`.
const NONCE: [u8; 32] = [0x42; 32];

static KEY: LazyLock<SigningKey> = LazyLock::new(|| {
    let mut bytes = [0; 32];
    loop {
        getrandom::fill(&mut bytes).unwrap();
        if let Ok(key) = SigningKey::from_slice(&bytes) {
            return key;
        }
    }
});

static KEYS: LazyLock<KeySet> = LazyLock::new(|| {
    let point = KEY.verifying_key().to_sec1_point(false);
    let (x, y) = (b64(point.x().unwrap()), b64(point.y().unwrap()));
    let set = json!({"keys": [{"kty": "EC", "crv": "P-256", "kid": "a", "x": x, "y": y}]});
    KeySet::read(set.to_string().as_bytes()).unwrap()
});

fn b64(bytes: &[u8]) -> String {
    URL_SAFE_NO_PAD.encode(bytes)
}

fn check_settings(bytes: &[u8]) {
    let Ok(oidc) = parse_writable::<Oidc>(bytes) else {
        return;
    };
    assert!(oidc.validate().is_empty());
    assert_eq!(oidc.issuer_url().unwrap().as_str(), oidc.issuer);
    assert_eq!(oidc.groups_claim.is_none(), oidc.roles.is_empty());
    let again: Oidc = parse_writable(canonical(&oidc).as_bytes()).unwrap();
    assert_eq!(canonical(&again), canonical(&oidc));
    if matches!(oidc.client_secret, Some(SecretField::Value(_))) {
        assert_eq!(again.client_secret, Some(SecretField::Stored));
    } else {
        assert_eq!(again, oidc);
    }
}

fn check_provider(bytes: &[u8]) {
    let issuer = ProviderUrl::parse(ISSUER).unwrap();
    let Ok(provider) = Provider::read(bytes, &issuer) else {
        return;
    };
    let document: Value = serde_json::from_slice(bytes).unwrap();
    assert_eq!(document["issuer"], ISSUER);
    for endpoint in [
        &provider.authorization_endpoint,
        &provider.token_endpoint,
        &provider.jwks_uri,
    ] {
        let text = endpoint.as_str();
        assert_eq!(endpoint.origin(), issuer.origin());
        assert!(text == "https://id.example.com" || text.starts_with(ISSUER));
    }
}

/// Checks a token as the answer to the login of the seeds.
fn accepted(token: &str) -> bool {
    let expected = Expected {
        issuer: &ProviderUrl::parse(ISSUER).unwrap(),
        client_id: CLIENT_ID,
        nonce: &Token::from_bytes(NONCE),
        started_at: NOW * 1000,
        now: NOW * 1000,
        reauthenticate: false,
        groups_claim: Some("groups"),
    };
    let Ok(identity) = verify(token, &KEYS, &expected) else {
        return false;
    };
    assert!((1..=MAX_SUBJECT_LEN).contains(&identity.subject.len()));
    let latest = identity.authenticated_at.unwrap_or_default();
    assert!(latest <= NOW * 1000);
    if let Some(shown) = identity.username.as_deref().and_then(shown_name) {
        assert!(shown.chars().count() <= MAX_SHOWN_NAME_CHARS + 1);
        assert!(!shown.chars().any(is_hidden_char));
    }
    if let Some(login) = identity.username.as_deref().and_then(login_name) {
        assert!((3..=32).contains(&login.as_str().len()));
    }
    true
}

fn check_claims(claims: &[u8]) {
    let message = format!("{}.{}", b64(br#"{"alg":"ES256","kid":"a"}"#), b64(claims));
    let signature: Signature = KEY.sign(message.as_bytes());
    if accepted(&format!("{message}.{}", b64(&signature.to_bytes()))) {
        let claims: Value = serde_json::from_slice(claims).unwrap();
        assert_eq!(claims["iss"], ISSUER);
        assert!(claims["aud"] == CLIENT_ID || claims["aud"] == json!([CLIENT_ID]));
        assert_eq!(claims["nonce"], "42".repeat(32));
        assert!(claims["exp"].as_i64().unwrap() > NOW - 60);
        assert!((NOW - 60..=NOW + 60).contains(&claims["iat"].as_i64().unwrap()));
    }
    assert!(!accepted(&format!("{message}.{}", b64(&[1; 64]))));
}

/// A header of the fuzzer's own above right claims, with a signature nobody made.
fn check_header(header: &[u8]) {
    let claims = json!({
        "iss": ISSUER, "sub": "5f3c", "aud": CLIENT_ID, "nonce": "42".repeat(32),
        "exp": NOW + 60, "iat": NOW,
    });
    let claims = b64(claims.to_string().as_bytes());
    for signature in [String::new(), b64(&[1; 64])] {
        assert!(!accepted(&format!("{}.{claims}.{signature}", b64(header))));
    }
}

fn check_answer(bytes: &[u8]) {
    if let Ok(answer) = parse_action::<ProviderAnswer>(bytes) {
        assert!(Token::parse(answer.state.as_bytes()).is_ok());
        assert!((1..=MAX_CODE_LEN).contains(&answer.code.len()));
        for text in [Some(&answer.code), answer.iss.as_ref()]
            .into_iter()
            .flatten()
        {
            assert!(text.bytes().all(|byte| (0x20..0x7f).contains(&byte)));
        }
        assert_eq!(format!("{answer:?}"), "ProviderAnswer { .. }");
    }
    if let Ok(request) = parse_action::<ProviderAccountRequest>(bytes) {
        assert!(Token::parse(request.ticket.as_bytes()).is_ok());
        assert!(Login::parse(&request.login).is_ok());
    }
}

fuzz_target!(|data: &[u8]| {
    let Some((reader, rest)) = data.split_first() else {
        return;
    };
    match reader {
        0 => check_provider(rest),
        1 => {
            if let Some(keys) = KeySet::read(rest) {
                assert!(keys.len() <= MAX_KEYS);
            }
        }
        2 => check_claims(rest),
        3 => check_header(rest),
        4 => {
            let _token = id_token(rest);
            assert!(token_error(rest).len() <= 22);
        }
        5 => {
            if let Ok(text) = std::str::from_utf8(rest) {
                assert!(!accepted(text));
                if let Ok(url) = ProviderUrl::parse(text) {
                    assert_eq!(url.as_str(), text);
                    assert!(text.starts_with(&url.origin().to_string()));
                    assert!(!text.contains(['@', '?', '#', '%', '\\']));
                }
            }
        }
        6 => check_answer(rest),
        _ => check_settings(data),
    }
});
