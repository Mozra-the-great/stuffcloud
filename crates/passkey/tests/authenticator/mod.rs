//! A software authenticator with its browser: takes the options of the API as JSON and answers
//! with what `PublicKeyCredential.toJSON()` returns, signed with a key made at run time. Every
//! part can be bent, so a test can say what a wrong ceremony looks like. The integration tests of
//! `app` include this file too.

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use ed25519_dalek::Signer as _;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

/// User presence.
pub(crate) const UP: u8 = 0x01;
/// User verification.
pub(crate) const UV: u8 = 0x04;
/// Backup eligible: the passkey can be synced.
pub(crate) const BE: u8 = 0x08;
/// Backed up: it is synced.
pub(crate) const BS: u8 = 0x10;
/// Attested credential data follows.
const AT: u8 = 0x40;

/// Fresh random bytes.
pub(crate) fn random<const N: usize>() -> [u8; N] {
    let mut bytes = [0_u8; N];
    getrandom::fill(&mut bytes).unwrap();
    bytes
}

pub(crate) fn b64(bytes: &[u8]) -> String {
    URL_SAFE_NO_PAD.encode(bytes)
}

pub(crate) fn unb64(text: &str) -> Vec<u8> {
    URL_SAFE_NO_PAD.decode(text).unwrap()
}

/// The private key of a passkey. Ed25519 is there to be refused.
#[derive(Clone)]
pub(crate) enum Key {
    Es256(p256::ecdsa::SigningKey),
    EdDsa(ed25519_dalek::SigningKey),
}

impl Key {
    pub(crate) fn es256() -> Self {
        loop {
            if let Ok(key) = p256::ecdsa::SigningKey::from_slice(&random::<32>()) {
                return Self::Es256(key);
            }
        }
    }

    pub(crate) fn ed25519() -> Self {
        Self::EdDsa(ed25519_dalek::SigningKey::from_bytes(&random()))
    }

    /// The public key in COSE.
    pub(crate) fn cose(&self) -> Vec<u8> {
        match self {
            Self::Es256(key) => {
                let point = key.verifying_key().to_sec1_point(false);
                // {1: 2, 3: -7, -1: 1, -2: x, -3: y}
                let mut out = vec![0xa5, 0x01, 0x02, 0x03, 0x26, 0x20, 0x01, 0x21, 0x58, 0x20];
                out.extend_from_slice(point.x().unwrap());
                out.extend_from_slice(&[0x22, 0x58, 0x20]);
                out.extend_from_slice(point.y().unwrap());
                out
            }
            Self::EdDsa(key) => {
                // {1: 1, 3: -8, -1: 6, -2: x}
                let mut out = vec![0xa4, 0x01, 0x01, 0x03, 0x27, 0x20, 0x06, 0x21, 0x58, 0x20];
                out.extend_from_slice(key.verifying_key().as_bytes());
                out
            }
        }
    }

    /// Signs like an authenticator: ECDSA in DER, Ed25519 as 64 bytes.
    pub(crate) fn sign(&self, message: &[u8]) -> Vec<u8> {
        match self {
            Self::Es256(key) => {
                let signature: p256::ecdsa::Signature = key.sign(message);
                signature.to_der().as_bytes().to_vec()
            }
            Self::EdDsa(key) => key.sign(message).to_bytes().to_vec(),
        }
    }
}

/// An authenticator that holds one passkey, and the browser in front of it.
#[derive(Clone)]
pub(crate) struct Authenticator {
    pub(crate) key: Key,
    pub(crate) credential_id: Vec<u8>,
    /// The user handle the passkey was made with (empty before).
    pub(crate) user_handle: Vec<u8>,
    /// The origin the browser is on.
    pub(crate) origin: String,
    /// The relying party the authenticator signs for (`None`: the one of the options).
    pub(crate) rp_id: Option<String>,
    /// The flags of every answer.
    pub(crate) flags: u8,
    /// The counter of the next answer.
    pub(crate) counter: u32,
    /// How much the counter grows with each signature (0: a synced passkey).
    pub(crate) step: u32,
    /// `crossOrigin` of the client data.
    pub(crate) cross_origin: bool,
    /// Whether a signature names the user handle.
    pub(crate) names_user: bool,
}

impl Authenticator {
    /// A synced passkey of a phone: counter 0 for good, backed up.
    pub(crate) fn synced(origin: &str) -> Self {
        Self {
            key: Key::es256(),
            credential_id: random::<16>().to_vec(),
            user_handle: Vec::new(),
            origin: origin.to_owned(),
            rp_id: None,
            flags: UP | UV | BE | BS,
            counter: 0,
            step: 0,
            cross_origin: false,
            names_user: true,
        }
    }

    /// A security key: bound to the device, counts its signatures.
    pub(crate) fn security_key(origin: &str) -> Self {
        Self {
            credential_id: random::<64>().to_vec(),
            flags: UP | UV,
            counter: 1,
            step: 1,
            ..Self::synced(origin)
        }
    }

    fn client_data(&self, kind: &str, challenge: &str) -> Vec<u8> {
        json!({
            "type": kind,
            "challenge": challenge,
            "origin": self.origin,
            "crossOrigin": self.cross_origin,
        })
        .to_string()
        .into_bytes()
    }

    fn authenticator_data(&self, rp_id: &str, extra: u8) -> Vec<u8> {
        let rp_id = self.rp_id.as_deref().unwrap_or(rp_id);
        let mut data = Sha256::digest(rp_id.as_bytes()).to_vec();
        data.push(self.flags | extra);
        data.extend_from_slice(&self.counter.to_be_bytes());
        data
    }

    /// `navigator.credentials.create()` with the `public_key` of the options.
    pub(crate) fn create(&mut self, options: &Value) -> Value {
        self.user_handle = unb64(options["user"]["id"].as_str().unwrap());
        let client_data =
            self.client_data("webauthn.create", options["challenge"].as_str().unwrap());
        let mut data = self.authenticator_data(options["rp"]["id"].as_str().unwrap(), AT);
        data.extend_from_slice(&[0; 16]);
        data.extend_from_slice(
            &u16::try_from(self.credential_id.len())
                .unwrap()
                .to_be_bytes(),
        );
        data.extend_from_slice(&self.credential_id);
        data.extend_from_slice(&self.key.cose());
        // {"fmt": "none", "attStmt": {}, "authData": data}
        let mut object = vec![0xa3, 0x63];
        object.extend_from_slice(b"fmt");
        object.push(0x64);
        object.extend_from_slice(b"none");
        object.push(0x67);
        object.extend_from_slice(b"attStmt");
        object.extend_from_slice(&[0xa0, 0x68]);
        object.extend_from_slice(b"authData");
        object.push(0x59);
        object.extend_from_slice(&u16::try_from(data.len()).unwrap().to_be_bytes());
        object.extend_from_slice(&data);
        let id = b64(&self.credential_id);
        json!({
            "id": id,
            "rawId": id,
            "type": "public-key",
            "authenticatorAttachment": "platform",
            "clientExtensionResults": {},
            "response": {
                "clientDataJSON": b64(&client_data),
                "attestationObject": b64(&object),
                "transports": ["internal", "hybrid"],
            },
        })
    }

    /// `navigator.credentials.get()` with the `public_key` of the options.
    pub(crate) fn get(&mut self, options: &Value) -> Value {
        self.counter += self.step;
        let client_data = self.client_data("webauthn.get", options["challenge"].as_str().unwrap());
        let data = self.authenticator_data(options["rpId"].as_str().unwrap(), 0);
        let mut message = data.clone();
        message.extend_from_slice(&Sha256::digest(&client_data));
        let id = b64(&self.credential_id);
        let mut answer = json!({
            "id": id,
            "rawId": id,
            "type": "public-key",
            "authenticatorAttachment": "platform",
            "clientExtensionResults": {},
            "response": {
                "clientDataJSON": b64(&client_data),
                "authenticatorData": b64(&data),
                "signature": b64(&self.key.sign(&message)),
            },
        });
        if self.names_user {
            answer["response"]["userHandle"] = Value::from(b64(&self.user_handle));
        }
        answer
    }
}
