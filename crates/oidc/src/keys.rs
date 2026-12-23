//! The keys a provider signs with (RFC 7517), as far as we take them.

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use jsonwebtoken::{Algorithm, DecodingKey};
use serde_json::{Map, Value};

use crate::json::{lists, object, text};

/// The algorithms of a signature we take. Never `none`, and never one with a shared secret: whoever
/// knows the public key could otherwise sign with it.
pub const ALGORITHMS: [&str; 2] = ["RS256", "ES256"];

/// Most keys read from one set; the rest is ignored. A provider has one or two.
pub const MAX_KEYS: usize = 32;

/// Bytes of an RSA modulus: 2048 to 4096 bits.
const RSA_BYTES: std::ops::RangeInclusive<usize> = 256..=512;

/// The one public exponent in use, 65537.
const RSA_EXPONENT: [u8; 3] = [1, 0, 1];

/// Bytes of a coordinate on P-256.
const P256_BYTES: usize = 32;

/// The algorithm with this name, when it is one of [`ALGORITHMS`].
pub(crate) fn algorithm(name: &str) -> Option<Algorithm> {
    match name {
        "RS256" => Some(Algorithm::RS256),
        "ES256" => Some(Algorithm::ES256),
        _ => None,
    }
}

/// One key.
#[derive(Clone)]
struct Key {
    id: Option<String>,
    algorithm: Algorithm,
    public: DecodingKey,
}

impl Key {
    /// Reads a key; `None` for one that is not for checking signatures with one of [`ALGORITHMS`].
    fn read(members: &Map<String, Value>) -> Option<Self> {
        let bytes = |name| URL_SAFE_NO_PAD.decode(text(members, name)?).ok();
        let (name, key) = match text(members, "kty")? {
            "RSA" => {
                let (n, e) = (bytes("n")?, bytes("e")?);
                // The highest bit of the first byte is set, so the length is the one it says.
                if !RSA_BYTES.contains(&n.len()) || n.first()? & 0x80 == 0 || e != RSA_EXPONENT {
                    return None;
                }
                ("RS256", DecodingKey::from_rsa_raw_components(&n, &e))
            }
            "EC" if text(members, "crv") == Some("P-256") => {
                if bytes("x")?.len() != P256_BYTES || bytes("y")?.len() != P256_BYTES {
                    return None;
                }
                let key = DecodingKey::from_ec_components(text(members, "x")?, text(members, "y")?)
                    .ok()?;
                ("ES256", key)
            }
            _ => return None,
        };
        let says = |member: &str, value: &str| {
            members
                .get(member)
                .is_none_or(|said| said.as_str() == Some(value))
        };
        if !says("alg", name) || !says("use", "sig") {
            return None;
        }
        if members.contains_key("key_ops") && lists(members, "key_ops", "verify") != Some(true) {
            return None;
        }
        let id = match members.get("kid") {
            None => None,
            Some(id) => Some(id.as_str()?.to_owned()),
        };
        Some(Self {
            id,
            algorithm: algorithm(name)?,
            public: key,
        })
    }
}

/// The keys of a provider that we can use.
#[derive(Clone)]
pub struct KeySet(Vec<Key>);

impl KeySet {
    /// Reads a key set. A key we cannot use is left out and does not stand in the way of the others.
    /// `None` when the document is no key set.
    #[must_use]
    pub fn read(document: &[u8]) -> Option<Self> {
        let members = object(document)?;
        let keys = members.get("keys")?.as_array()?;
        Some(Self(
            keys.iter()
                .take(MAX_KEYS)
                .filter_map(|key| Key::read(key.as_object()?))
                .collect(),
        ))
    }

    /// How many keys can be used.
    #[must_use]
    pub fn len(&self) -> usize {
        self.0.len()
    }

    /// Whether no key can be used.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The key a token names. A token without a key id is checked only when there is no choice, and so
    /// is one whose key id two keys have.
    pub(crate) fn find(&self, id: Option<&str>, algorithm: Algorithm) -> Option<&DecodingKey> {
        let mut found = self
            .0
            .iter()
            .filter(|key| key.algorithm == algorithm && (id.is_none() || key.id.as_deref() == id));
        match (found.next(), found.next()) {
            (Some(only), None) => Some(&only.public),
            _ => None,
        }
    }
}
