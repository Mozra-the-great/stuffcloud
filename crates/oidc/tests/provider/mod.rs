//! A software provider: keys made at run time, a discovery document, a key set and ID tokens. Every
//! part can be bent, so a test can say what a wrong answer looks like.

use std::sync::LazyLock;

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use p256::ecdsa::signature::Signer as _;
use rsa::pkcs1v15;
use rsa::signature::SignatureEncoding as _;
use rsa::traits::PublicKeyParts as _;
use serde_json::{Value, json};
use sha2::Sha256;

pub(crate) const ISSUER: &str = "https://id.example.com/application/o/stuffcloud/";
pub(crate) const CLIENT_ID: &str = "stuffcloud";

/// Fresh random bytes.
pub(crate) fn random<const N: usize>() -> [u8; N] {
    let mut bytes = [0_u8; N];
    getrandom::fill(&mut bytes).unwrap();
    bytes
}

pub(crate) fn b64(bytes: &[u8]) -> String {
    URL_SAFE_NO_PAD.encode(bytes)
}

/// Making an RSA key takes a while, so there is one per process.
static RSA: LazyLock<rsa::PrivateKey> = LazyLock::new(|| {
    rsa::PrivateKey::new(&mut rand_core::UnwrapErr(getrandom::SysRng), 2048).unwrap()
});

/// A key of the provider.
#[derive(Clone)]
pub(crate) enum Key {
    Es256(p256::ecdsa::SigningKey),
    Rs256(rsa::PrivateKey),
}

impl Key {
    pub(crate) fn es256() -> Self {
        loop {
            if let Ok(key) = p256::ecdsa::SigningKey::from_slice(&random::<32>()) {
                return Self::Es256(key);
            }
        }
    }

    pub(crate) fn rs256() -> Self {
        Self::Rs256(RSA.clone())
    }

    pub(crate) fn algorithm(&self) -> &'static str {
        match self {
            Self::Es256(_) => "ES256",
            Self::Rs256(_) => "RS256",
        }
    }

    /// The public key as the key set lists it.
    pub(crate) fn jwk(&self, id: &str) -> Value {
        match self {
            Self::Es256(key) => {
                let point = key.verifying_key().to_sec1_point(false);
                json!({
                    "kty": "EC", "crv": "P-256", "alg": "ES256", "use": "sig", "kid": id,
                    "x": b64(point.x().unwrap()), "y": b64(point.y().unwrap()),
                })
            }
            Self::Rs256(key) => json!({
                "kty": "RSA", "alg": "RS256", "use": "sig", "kid": id,
                "n": b64(&key.n_bytes()), "e": b64(&key.e_bytes()),
            }),
        }
    }

    pub(crate) fn sign(&self, message: &[u8]) -> Vec<u8> {
        match self {
            Self::Es256(key) => {
                let signature: p256::ecdsa::Signature = key.sign(message);
                signature.to_bytes().to_vec()
            }
            Self::Rs256(key) => pkcs1v15::SigningKey::<Sha256>::new(key.clone())
                .sign(message)
                .to_vec(),
        }
    }
}

/// A token of these parts, signed by `key`.
pub(crate) fn signed(header: &Value, claims: &str, key: &Key) -> String {
    let message = format!(
        "{}.{}",
        b64(header.to_string().as_bytes()),
        b64(claims.as_bytes())
    );
    let signature = b64(&key.sign(message.as_bytes()));
    format!("{message}.{signature}")
}

/// The discovery document of a provider that does everything right.
pub(crate) fn discovery() -> Value {
    json!({
        "issuer": ISSUER,
        "authorization_endpoint": "https://id.example.com/application/o/authorize/",
        "token_endpoint": "https://id.example.com/application/o/token/",
        "jwks_uri": "https://id.example.com/application/o/stuffcloud/jwks/",
        "response_types_supported": ["code", "id_token"],
        "id_token_signing_alg_values_supported": ["RS256"],
        "token_endpoint_auth_methods_supported": ["client_secret_post", "client_secret_basic"],
        "code_challenge_methods_supported": ["plain", "S256"]
    })
}
