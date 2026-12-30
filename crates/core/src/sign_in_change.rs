//! Changes to the ways an account is logged in to, and to its API tokens (ADR 0040, ADR 0042): what the
//! owner is told, by mail and on the account page.
//!
//! A change has a kind and a time and nothing else: no name of a passkey, no address, no session. The
//! owner knows what they did themselves, and whoever reads along learns nothing they could use.

use std::fmt;

use serde::Serialize;

use crate::session::MINUTE_MS;

/// What changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum SignInChange {
    /// A passkey was added.
    PasskeyAdded,
    /// A passkey was removed.
    PasskeyRemoved,
    /// An authenticator app was set up.
    TotpOn,
    /// The authenticator app was switched off.
    TotpOff,
    /// The recovery codes were replaced.
    RecoveryCodesRenewed,
    /// The password was changed by somebody who knew the old one.
    PasswordChanged,
    /// A new password was set with a reset link.
    PasswordReset,
    /// The operator switched the second factor off and removed the passkeys.
    SecondFactorReset,
    /// An API token was made, by a session or by the operator: no way to sign in, but one that lasts.
    ApiTokenCreated,
    /// An API token got a new secret, more scopes or a later end that way.
    ApiTokenChanged,
    /// A session of the account made an API token of a service account, which is none of its own (ADR 0046).
    ServiceTokenCreated,
    /// With the account, an API token of a service account got a new secret, more scopes or a later end, or a
    /// higher role of the service account gave it back scopes that slept.
    ServiceTokenChanged,
    /// An account of the provider was linked: whoever has it logs in without the password (ADR 0043).
    ProviderLinked,
    /// An account of the provider was unlinked.
    ProviderUnlinked,
    /// An admin restricted the account to the login through the provider; every other way in was removed (ADR 0081).
    ProviderOnlyOn,
    /// An admin lifted that restriction.
    ProviderOnlyOff,
}

impl SignInChange {
    /// Every kind.
    pub const ALL: [Self; 16] = [
        Self::PasskeyAdded,
        Self::PasskeyRemoved,
        Self::TotpOn,
        Self::TotpOff,
        Self::RecoveryCodesRenewed,
        Self::PasswordChanged,
        Self::PasswordReset,
        Self::SecondFactorReset,
        Self::ApiTokenCreated,
        Self::ApiTokenChanged,
        Self::ServiceTokenCreated,
        Self::ServiceTokenChanged,
        Self::ProviderLinked,
        Self::ProviderUnlinked,
        Self::ProviderOnlyOn,
        Self::ProviderOnlyOff,
    ];

    /// The name in the API and in the database.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::PasskeyAdded => "passkey_added",
            Self::PasskeyRemoved => "passkey_removed",
            Self::TotpOn => "totp_on",
            Self::TotpOff => "totp_off",
            Self::RecoveryCodesRenewed => "recovery_codes_renewed",
            Self::PasswordChanged => "password_changed",
            Self::PasswordReset => "password_reset",
            Self::SecondFactorReset => "second_factor_reset",
            Self::ApiTokenCreated => "api_token_created",
            Self::ApiTokenChanged => "api_token_changed",
            Self::ServiceTokenCreated => "service_token_created",
            Self::ServiceTokenChanged => "service_token_changed",
            Self::ProviderLinked => "provider_linked",
            Self::ProviderUnlinked => "provider_unlinked",
            Self::ProviderOnlyOn => "provider_only_on",
            Self::ProviderOnlyOff => "provider_only_off",
        }
    }

    /// The kind with this name.
    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.as_str() == name)
    }
}

impl fmt::Display for SignInChange {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// How many changes of each kind an account keeps: the newest ones. Counted per kind, so that
/// repeating one change pushes no other kind out of the list.
pub const KEPT_PER_KIND: u32 = 5;

/// How many mails about changes of one kind an account gets in [`MAIL_WINDOW_MS`]. Counted per kind,
/// so that no other change can use up the mail about this one.
pub const MAILS_PER_KIND: u32 = 3;

/// The window of [`MAILS_PER_KIND`]: an hour.
pub const MAIL_WINDOW_MS: i64 = 60 * MINUTE_MS;

/// How long after a change its mail is still sent, first attempt or retry: an hour. Longer than every retry
/// takes, and time enough to put mail settings right that somebody broke; after that it is old news.
pub const NOTICE_MAX_AGE_MS: i64 = 60 * MINUTE_MS;

/// How long the one who makes an attempt has for it before another one may be made: 20 minutes, many times
/// what one attempt can take. It starts with the attempt and not while the mail waits for its place, so it only
/// runs out when the process stopped.
pub const NOTICE_ATTEMPT_MS: i64 = 20 * MINUTE_MS;

/// Whether a change is mailed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mailing {
    /// It is not: there were enough mails about this kind for now.
    Skip,
    /// It is.
    Send,
    /// It is, as the last one for now; the mail says so, so that silence is no surprise.
    SendLast,
}

/// Whether to mail a change when `sent` mails about its kind lie in the window.
#[must_use]
pub const fn mailing(sent: u32) -> Mailing {
    match MAILS_PER_KIND.saturating_sub(sent) {
        0 => Mailing::Skip,
        1 => Mailing::SendLast,
        _ => Mailing::Send,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_names_are_the_ones_of_the_documents_and_read_back() {
        let names: Vec<&str> = SignInChange::ALL.map(SignInChange::as_str).to_vec();
        assert_eq!(
            names,
            [
                "passkey_added",
                "passkey_removed",
                "totp_on",
                "totp_off",
                "recovery_codes_renewed",
                "password_changed",
                "password_reset",
                "second_factor_reset",
                "api_token_created",
                "api_token_changed",
                "service_token_created",
                "service_token_changed",
                "provider_linked",
                "provider_unlinked",
                "provider_only_on",
                "provider_only_off",
            ]
        );
        for kind in SignInChange::ALL {
            assert_eq!(serde_json::to_value(kind).unwrap(), kind.as_str());
            assert_eq!(kind.to_string(), kind.as_str());
            assert_eq!(SignInChange::parse(kind.as_str()), Some(kind));
        }
        for other in ["", "passkey", "PASSKEY_ADDED", "totp_on "] {
            assert_eq!(SignInChange::parse(other), None, "{other:?}");
        }
    }

    #[test]
    fn three_mails_of_a_kind_and_the_third_says_it_is_the_last() {
        assert_eq!(mailing(0), Mailing::Send);
        assert_eq!(mailing(1), Mailing::Send);
        assert_eq!(mailing(2), Mailing::SendLast);
        assert_eq!(mailing(3), Mailing::Skip);
        assert_eq!(mailing(u32::MAX), Mailing::Skip);
        assert_eq!(MAIL_WINDOW_MS, 3_600_000);
        assert_eq!(NOTICE_MAX_AGE_MS, 3_600_000);
        assert_eq!(NOTICE_ATTEMPT_MS, 1_200_000);
    }
}
