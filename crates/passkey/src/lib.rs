//! The WebAuthn ceremonies of stuffcloud (A-04, SPEC 6, ADR 0031): the one place that knows the
//! library that checks them (`webauthn-rs-core`). Everything that goes in or out is plain data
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
//! The library reads some things more generously than we want. `format` reads the same bytes a
//! second time and strictly; an answer has to pass both.
//!
//! The crate is pure: no randomness, no storage, no log line, and no verdict depends on a clock (the
//! library reads it for certificate chains, which we never ask it to follow).

mod format;

use std::fmt;
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use stuffcloud_core::passkey::{
    CHALLENGE_BYTES, NewCredential, RelyingParty, SignedCredential, USER_HANDLE_BYTES,
};
use tracing::Dispatch;
use url::Url;
use webauthn_rs_core::WebauthnCore;
use webauthn_rs_core::error::WebauthnError;
use webauthn_rs_core::proto::{
    AttestationFormat, AuthenticationExtensionsClientOutputs, AuthenticationState,
    AuthenticatorAssertionResponseRaw, AuthenticatorAttestationResponseRaw, COSEAlgorithm, COSEKey,
    COSEKeyType, Credential, ECDSACurve, ParsedAttestation, ParsedAttestationData,
    PublicKeyCredential, RegisterPublicKeyCredential, RegisteredExtensions,
    RegistrationExtensionsClientOutputs, RegistrationState, UserVerificationPolicy,
};

/// The signature algorithms a passkey may use (COSE numbers), the preferred first: ECDSA with P-256
/// (what nearly every authenticator has) and RSA with SHA-256 and 2048 bits (older Windows Hello).
/// The library cannot check Ed25519, so it is not offered (ADR 0034).
pub const ALGORITHMS: [i64; 2] = [-7, -257];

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
fn refusal(error: &WebauthnError) -> Refusal {
    match error {
        WebauthnError::InvalidClientDataType => Refusal::Kind,
        WebauthnError::MismatchedChallenge => Refusal::Challenge,
        WebauthnError::InvalidRPOrigin => Refusal::Origin,
        WebauthnError::InvalidRPIDHash => Refusal::RelyingParty,
        WebauthnError::UserNotPresent => Refusal::NotPresent,
        WebauthnError::UserNotVerified => Refusal::NotVerified,
        WebauthnError::COSEKeyInvalidAlgorithm
        | WebauthnError::COSEKeyInvalidType
        | WebauthnError::SshPublicKeyEDUnsupported
        | WebauthnError::CredentialAlteredAlgFromRequest => Refusal::Algorithm,
        WebauthnError::AuthenticationFailure
        | WebauthnError::SignatureInvalid
        | WebauthnError::AttestationStatementSigInvalid => Refusal::Signature,
        WebauthnError::CredentialPossibleCompromise => Refusal::Counter,
        WebauthnError::CredentialBackupEligibilityInconsistent => Refusal::Backup,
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

/// Runs a check of the library without its log lines: it writes at `error` what a stranger sent,
/// and at `trace` the challenge. What is worth a line is the caller's to log ([`Refusal::code`]).
fn quietly<T>(check: impl FnOnce() -> Result<T, WebauthnError>) -> Result<T, Refusal> {
    tracing::dispatcher::with_default(&Dispatch::none(), check).map_err(|error| refusal(&error))
}

/// The bytes of a member of an answer.
fn member(text: &str) -> Result<Vec<u8>, Refusal> {
    decode(text).ok_or(Refusal::Malformed)
}

/// The state of a ceremony, as the library would have made it when it started. Its own start
/// draws the challenge itself and hands out a state that is only good to be stored; ours is open in
/// `app::ceremonies`, so the state is built when the answer comes. It never leaves this crate.
fn state<T: serde::de::DeserializeOwned>(state: serde_json::Value) -> Result<T, Refusal> {
    serde_json::from_value(state).map_err(|_error| Refusal::Malformed)
}

/// Reads a COSE key we can check signatures with: one of [`ALGORITHMS`], and for it the one kind
/// of key it belongs to. The library would take P-384 under the number of ES256, and a short RSA
/// modulus behind leading zeros.
fn public_key(cose: &[u8]) -> Result<COSEKey, Refusal> {
    let algorithm = format::algorithm(cose)?;
    if !ALGORITHMS.map(i128::from).contains(&algorithm) {
        return Err(Refusal::Algorithm);
    }
    let value: serde_cbor_2::Value =
        serde_cbor_2::from_slice(cose).map_err(|_error| Refusal::Malformed)?;
    let key = quietly(|| COSEKey::try_from(&value))?;
    let fits = match &key.key {
        COSEKeyType::EC_EC2(key) => key.curve == ECDSACurve::SECP256R1,
        // The library wants 256 bytes; the first bit makes them 2048 bits.
        COSEKeyType::RSA(key) => key.n.first().is_some_and(|first| *first >= 0x80),
        COSEKeyType::EC_OKP(_) => false,
    };
    if fits {
        Ok(key)
    } else {
        Err(Refusal::Malformed)
    }
}

/// Whether [`Verifier::verify`] can check signatures with this stored key: a passkey whose key it
/// cannot read, such as one with Ed25519 from before ADR 0034, logs nobody in.
#[must_use]
pub fn can_check(cose: &[u8]) -> bool {
    public_key(cose).is_ok()
}

/// The extension of an attestation certificate with the model number of the authenticator.
const MODEL_EXTENSION: &str = "1.3.6.1.4.1.45724.1.1.4";

/// Checks the certificate of an attestation statement, when it has one: an uncompressed P-256 key
/// (65 bytes; the library also takes P-384 and RSA), a model number of exactly 16 bytes and, in the
/// `packed` format, a subject whose texts are texts. That is only about its form: who issued it is
/// not checked, and nothing follows from it.
fn has_accepted_certificate(made: &Credential) -> bool {
    let ParsedAttestationData::Basic(chain) = &made.attestation.data else {
        return true;
    };
    chain.first().is_some_and(|leaf| {
        let leaf = leaf.tbs_certificate();
        let subject = leaf.subject();
        let is_readable = matches!(subject.country(), Ok(Some(_)))
            && matches!(subject.organization(), Ok(Some(_)))
            && matches!(subject.organization_unit(), Ok(Some(_)))
            && matches!(subject.common_name(), Ok(Some(_)));
        let key = leaf
            .subject_public_key_info()
            .subject_public_key
            .as_bytes();
        let mut extensions = leaf.extensions().into_iter().flatten();
        (is_readable || made.attestation_format != AttestationFormat::Packed)
            && key.is_some_and(|key| key.len() == 65)
            && extensions.all(|extension| {
                extension.extn_id.to_string() != MODEL_EXTENSION
                    || matches!(extension.extn_value.as_bytes(), [0x04, 0x10, model @ ..] if model.len() == 16)
            })
    })
}

/// Checks ceremonies for one relying party.
#[derive(Debug, Clone)]
pub struct Verifier {
    webauthn: WebauthnCore,
    origin: String,
}

impl Verifier {
    /// A verifier for the relying party of the app address.
    #[must_use]
    pub fn new(party: &RelyingParty) -> Self {
        // An origin that is no address would leave the list empty, and then nothing is accepted.
        let origins = Url::parse(party.origin()).into_iter().collect();
        Self {
            webauthn: WebauthnCore::new_unsafe_experts_only(
                party.id(),
                party.id(),
                origins,
                // Only for options the library writes, which we do not use: the age of a ceremony is
                // the caller's to check, with its own clock.
                Duration::ZERO,
                Some(false),
                Some(false),
            ),
            origin: party.origin().to_owned(),
        }
    }

    /// Checks the answer to a registration. The user handle is not part of the answer: it belongs
    /// to the ceremony and is stored by the caller.
    ///
    /// # Errors
    ///
    /// The first check that failed.
    pub fn register(
        &self,
        challenge: &[u8; CHALLENGE_BYTES],
        _user_handle: &[u8; USER_HANDLE_BYTES],
        answer: &NewCredential,
    ) -> Result<Registered, Refusal> {
        let id = member(&answer.id)?;
        let client_data_json = member(&answer.response.client_data_json)?;
        let attestation_object = member(&answer.response.attestation_object)?;
        format::client_data(&client_data_json, &self.origin)?;
        let attested = format::attestation_object(&attestation_object)?;
        // The library reads the id from the attested data and leaves the one beside it alone.
        if attested.id != id {
            return Err(Refusal::Malformed);
        }
        let public_key_cose = attested.key.to_vec();

        let algorithms: Vec<COSEAlgorithm> = ALGORITHMS
            .into_iter()
            .filter_map(|number| COSEAlgorithm::try_from(number).ok())
            .collect();
        let state: RegistrationState = state(serde_json::json!({
            "policy": UserVerificationPolicy::Required,
            "exclude_credentials": [],
            "challenge": encode(challenge),
            "credential_algorithms": algorithms,
            "require_resident_key": true,
            "authenticator_attachment": null,
            "extensions": {},
            "allow_synchronised_authenticators": true,
        }))?;
        let response = RegisterPublicKeyCredential {
            id: answer.id.clone(),
            raw_id: id,
            response: AuthenticatorAttestationResponseRaw {
                attestation_object,
                client_data_json,
                transports: None,
            },
            type_: answer.kind.clone(),
            extensions: RegistrationExtensionsClientOutputs::default(),
        };
        let made = quietly(|| self.webauthn.register_credential(&response, &state, None))?;
        // What is stored is what a login reads: only a key that `verify` takes is registered.
        let _key = public_key(&public_key_cose)?;
        if !has_accepted_certificate(&made) {
            return Err(Refusal::Malformed);
        }
        Ok(Registered {
            credential_id: made.cred_id,
            public_key: public_key_cose,
            counter: made.counter,
            backup_eligible: made.backup_eligible,
            backed_up: made.backup_state,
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
        let id = member(&answer.id)?;
        if id != known.credential_id {
            return Err(Refusal::Signature);
        }
        // The library leaves the user handle to its caller.
        let user_handle = answer
            .response
            .user_handle
            .as_deref()
            .map(member)
            .transpose()?;
        let named = match &user_handle {
            Some(named) => *named == known.user_handle,
            None => handle == Handle::Optional,
        };
        if !named {
            return Err(Refusal::UserHandle);
        }
        let client_data_json = member(&answer.response.client_data_json)?;
        let authenticator_data = member(&answer.response.authenticator_data)?;
        let signature = member(&answer.response.signature)?;
        format::client_data(&client_data_json, &self.origin)?;
        format::authenticator_data(&authenticator_data)?;

        let stored = Credential {
            cred_id: known.credential_id.clone(),
            cred: public_key(&known.public_key)?,
            counter: known.counter,
            transports: None,
            user_verified: true,
            backup_eligible: known.backup_eligible,
            backup_state: false,
            registration_policy: UserVerificationPolicy::Required,
            extensions: RegisteredExtensions::none(),
            attestation: ParsedAttestation::default(),
            attestation_format: AttestationFormat::None,
        };
        let state: AuthenticationState = state(serde_json::json!({
            "credentials": [],
            "policy": UserVerificationPolicy::Required,
            "challenge": encode(challenge),
            "appid": null,
            "allow_backup_eligible_upgrade": false,
        }))?;
        let response = PublicKeyCredential {
            id: answer.id.clone(),
            raw_id: id,
            response: AuthenticatorAssertionResponseRaw {
                authenticator_data,
                client_data_json,
                signature,
                user_handle,
            },
            extensions: AuthenticationExtensionsClientOutputs::default(),
            type_: answer.kind.clone(),
        };
        quietly(|| {
            self.webauthn
                .authenticate_single_credential(&response, &state, &stored)
        })
        .map(|signed| Signed {
            counter: signed.counter(),
            backed_up: signed.backup_state(),
        })
    }
}

#[cfg(test)]
#[path = "lib_tests.rs"]
mod tests;
