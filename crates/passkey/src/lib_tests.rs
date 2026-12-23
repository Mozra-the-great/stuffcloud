use super::*;

/// The strict reader finds some of these first, so a ceremony alone does not show every name.
#[test]
fn each_error_of_the_library_has_its_reason() {
    for (error, reason) in [
        (WebauthnError::InvalidClientDataType, Refusal::Kind),
        (WebauthnError::MismatchedChallenge, Refusal::Challenge),
        (WebauthnError::InvalidRPOrigin, Refusal::Origin),
        (WebauthnError::InvalidRPIDHash, Refusal::RelyingParty),
        (WebauthnError::UserNotPresent, Refusal::NotPresent),
        (WebauthnError::UserNotVerified, Refusal::NotVerified),
        (WebauthnError::COSEKeyInvalidAlgorithm, Refusal::Algorithm),
        (WebauthnError::COSEKeyInvalidType, Refusal::Algorithm),
        (WebauthnError::SshPublicKeyEDUnsupported, Refusal::Algorithm),
        (
            WebauthnError::CredentialAlteredAlgFromRequest,
            Refusal::Algorithm,
        ),
        (WebauthnError::AuthenticationFailure, Refusal::Signature),
        (WebauthnError::SignatureInvalid, Refusal::Signature),
        (
            WebauthnError::AttestationStatementSigInvalid,
            Refusal::Signature,
        ),
        (
            WebauthnError::CredentialPossibleCompromise,
            Refusal::Counter,
        ),
        (
            WebauthnError::CredentialBackupEligibilityInconsistent,
            Refusal::Backup,
        ),
        (WebauthnError::CredentialCrossOrigin, Refusal::Malformed),
        (WebauthnError::X509DerInvalid, Refusal::Malformed),
    ] {
        assert_eq!(refusal(&error), reason, "{error:?}");
    }
}
