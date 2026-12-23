//! The WebAuthn ceremonies of stuffcloud (A-04, SPEC 6, ADR 0031): the one place that knows the
//! library that checks them (`passkey-auth`). Everything that goes in or out is plain data
//! (bytes, numbers, the request documents of [`stuffcloud_core::passkey`]), so another library can
//! take its place without a change of the database or the API.
//!
//! What a [`Verifier`] accepts, always:
//!
//! - the challenge it is given, once more in the signed client data (whether that challenge is
//!   still open, and whose it is, is the caller's to know: `app::ceremonies`);
//! - the one origin and the relying party id of the configured app address, exactly; a ceremony
//!   from a frame of another origin is refused;
//! - **user presence and user verification**: the authenticator checked a PIN, a fingerprint or a
//!   face. That is what makes a passkey two factors in one;
//! - one of [`ALGORITHMS`];
//! - for a signature: the stored key, the user handle the passkey was made with, a counter that
//!   grows (or stays 0 for good, as synced passkeys do), and the backup eligibility it was
//!   registered with.
//!
//! The attestation of a new passkey (who built the authenticator) is not asked for and not kept:
//! the instance has no list of trusted makers to check it against, and it would tell the operator
//! what device a person uses.
//!
//! The crate is pure: no clock, no randomness, no storage.

use std::fmt;

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use passkey_auth::{
    AuthenticationResponse, AuthenticationState, Challenge, CosePublicKey, CredentialId, Error,
    PasskeyCredential, RegistrationResponse, RegistrationState, Webauthn,
};
use stuffcloud_core::passkey::{
    CHALLENGE_BYTES, NewCredential, RelyingParty, SignedCredential, USER_HANDLE_BYTES,
};

/// The signature algorithms a new passkey may use (COSE numbers), the preferred first: Ed25519,
/// ECDSA with P-256 (what nearly every authenticator has) and RSA with SHA-256 (older Windows
/// Hello).
pub const ALGORITHMS: [i64; 3] = [-8, -7, -257];

/// Bytes as unpadded base64url, how WebAuthn writes them in JSON.
#[must_use]
pub fn encode(bytes: &[u8]) -> String {
    URL_SAFE_NO_PAD.encode(bytes)
}

/// The bytes of an unpadded base64url text; `None` when it is not the canonical text of any.
#[must_use]
pub fn decode(text: &str) -> Option<Vec<u8>> {
    URL_SAFE_NO_PAD.decode(text).ok()
}

/// Why an answer of an authenticator was refused. For logs and tests: a client is told only
/// that it was.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Refusal {
    /// Something in the answer cannot be read, or breaks a rule of its format.
    Malformed,
    /// The client data is of the other kind of ceremony.
    Kind,
    /// Another challenge was signed.
    Challenge,
    /// The ceremony ran on another origin.
    Origin,
    /// The passkey belongs to another relying party.
    RelyingParty,
    /// Nobody touched the authenticator.
    NotPresent,
    /// The authenticator did not verify the person (no PIN, fingerprint or face).
    NotVerified,
    /// The key uses an algorithm that was not offered.
    Algorithm,
    /// The user handle is missing or not the one the passkey was made with.
    UserHandle,
    /// The signature is not of the stored key.
    Signature,
    /// The signature counter did not grow: the authenticator may have been cloned.
    Counter,
    /// The passkey changed between device-bound and synced, which it cannot.
    Backup,
}

impl Refusal {
    /// A short stable name for logs.
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::Malformed => "malformed",
            Self::Kind => "kind",
            Self::Challenge => "challenge",
            Self::Origin => "origin",
            Self::RelyingParty => "relying_party",
            Self::NotPresent => "not_present",
            Self::NotVerified => "not_verified",
            Self::Algorithm => "algorithm",
            Self::UserHandle => "user_handle",
            Self::Signature => "signature",
            Self::Counter => "counter",
            Self::Backup => "backup",
        }
    }
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "the passkey was refused: {}", self.code())
    }
}

impl std::error::Error for Refusal {}

/// The errors of the library in our words. What has no name of its own is a format error.
fn refusal(error: &Error) -> Refusal {
    match error {
        Error::ClientDataType { .. } => Refusal::Kind,
        Error::ChallengeMismatch => Refusal::Challenge,
        Error::OriginMismatch { .. } => Refusal::Origin,
        Error::RpIdHashMismatch => Refusal::RelyingParty,
        Error::UserNotPresent => Refusal::NotPresent,
        Error::UserNotVerified => Refusal::NotVerified,
        Error::UnsupportedAlg(_) => Refusal::Algorithm,
        Error::UserHandleMismatch => Refusal::UserHandle,
        Error::BadSignature => Refusal::Signature,
        Error::CounterReplay { .. } => Refusal::Counter,
        Error::BackupEligibilityChanged { .. } => Refusal::Backup,
        _ => Refusal::Malformed,
    }
}

/// A new passkey that passed the checks: what the database keeps of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Registered {
    /// The credential id the authenticator chose.
    pub credential_id: Vec<u8>,
    /// The public key (COSE, as the authenticator sent it).
    pub public_key: Vec<u8>,
    /// The signature counter.
    pub counter: u32,
    /// Whether the passkey can be synced between devices.
    pub backup_eligible: bool,
    /// Whether it is synced now.
    pub backed_up: bool,
}

/// A stored passkey, as a signature is checked against it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Known {
    /// The credential id.
    pub credential_id: Vec<u8>,
    /// The public key (COSE).
    pub public_key: Vec<u8>,
    /// The counter of the last signature.
    pub counter: u32,
    /// Whether the passkey can be synced between devices.
    pub backup_eligible: bool,
    /// The user handle it was made with.
    pub user_handle: Vec<u8>,
}

/// A signature that passed the checks: what changes about the passkey.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Signed {
    /// The new counter.
    pub counter: u32,
    /// Whether the passkey is synced now.
    pub backed_up: bool,
}

/// Whether an answer has to name the user handle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Handle {
    /// The login named nobody: the handle is what says whose passkey it is.
    Required,
    /// The ceremony was started for an account: an authenticator may leave the handle out (it has
    /// to be the right one when it is there).
    Optional,
}

/// Checks ceremonies for one relying party.
#[derive(Debug, Clone)]
pub struct Verifier {
    webauthn: Webauthn,
}

impl Verifier {
    /// A verifier for the relying party of the app address.
    #[must_use]
    pub fn new(party: &RelyingParty) -> Self {
        Self {
            webauthn: Webauthn::new(party.id(), party.id(), party.origin())
                .require_user_verification(true)
                .strict_base64(true),
        }
    }

    /// Checks the answer to a registration.
    ///
    /// # Errors
    ///
    /// The first check that failed.
    pub fn register(
        &self,
        challenge: &[u8; CHALLENGE_BYTES],
        user_handle: &[u8; USER_HANDLE_BYTES],
        answer: &NewCredential,
    ) -> Result<Registered, Refusal> {
        let state = RegistrationState {
            challenge: Challenge(challenge.to_vec()),
            user_id: user_handle.to_vec(),
            // The age of a ceremony is the caller's to check, with its own clock.
            created_at: 0,
        };
        let response = RegistrationResponse {
            id: answer.id.clone(),
            transports: Vec::new(),
            attestation_object: answer.response.attestation_object.clone(),
            client_data_json: answer.response.client_data_json.clone(),
        };
        let made = self
            .webauthn
            .finish_registration(&state, &response)
            .map_err(|error| refusal(&error))?;
        // The library reads the id from the attested data and leaves the one beside it alone.
        if decode(&answer.id).as_deref() != Some(made.id.as_bytes()) {
            return Err(Refusal::Malformed);
        }
        Ok(Registered {
            credential_id: made.id.0,
            public_key: made.public_key_cose.0,
            counter: made.counter,
            backup_eligible: made.backup_eligible.unwrap_or(false),
            backed_up: made.backup_state.unwrap_or(false),
        })
    }

    /// Checks a signature against the stored passkey `known`.
    ///
    /// # Errors
    ///
    /// The first check that failed.
    pub fn verify(
        &self,
        challenge: &[u8; CHALLENGE_BYTES],
        handle: Handle,
        answer: &SignedCredential,
        known: &Known,
    ) -> Result<Signed, Refusal> {
        if handle == Handle::Required && answer.response.user_handle.is_none() {
            return Err(Refusal::UserHandle);
        }
        let state = AuthenticationState {
            challenge: Challenge(challenge.to_vec()),
            allow_credentials: Vec::new(),
            created_at: 0,
            user_handle: Some(known.user_handle.clone()),
        };
        let response = AuthenticationResponse {
            id: answer.id.clone(),
            authenticator_data: answer.response.authenticator_data.clone(),
            signature: answer.response.signature.clone(),
            client_data_json: answer.response.client_data_json.clone(),
            user_handle: answer.response.user_handle.clone(),
        };
        let mut stored = PasskeyCredential::new(
            CredentialId(known.credential_id.clone()),
            CosePublicKey(known.public_key.clone()),
            known.counter,
        );
        stored.backup_eligible = Some(known.backup_eligible);
        self.webauthn
            .finish_authentication(&state, &response, &stored)
            .map(|signed| Signed {
                counter: signed.new_counter,
                backed_up: signed.backup_state,
            })
            .map_err(|error| refusal(&error))
    }
}
