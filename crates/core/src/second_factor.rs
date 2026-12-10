//! The second factor of an account (A-05, SPEC 6, ADR 0020): what a person types, the request
//! documents of its endpoints and the time rules of the sign-in challenge and of step-up.
//!
//! - [`SecondFactor`] is what the second step of a login and of a step-up takes: a six-digit
//!   code from the authenticator app ([`crate::totp`]) or a recovery code ([`crate::recovery`]).
//!   The two cannot be confused: a code has six digits, a recovery code sixteen symbols.
//! - A **sign-in challenge** is what the password step of a login hands out when the account has
//!   a second factor: an opaque token, valid for [`CHALLENGE_TTL_MS`], good for
//!   [`MAX_CHALLENGE_FAILURES`] wrong codes and for one success, at most
//!   [`MAX_CHALLENGES_PER_USER`] open at a time per account.
//! - **Step-up** is a mark on a session: the person entered the password (and the second factor)
//!   again at `stepped_up_at`. It counts for [`STEP_UP_MS`]; [`step_up_active`] is the one place
//!   that says whether it still does. Which routes need it is declared with the route
//!   (`Requirement::StepUp` in [`crate::policy`]).

use std::fmt;

use serde::Deserialize;

use crate::account::{MAX_PASSWORD_BYTES, bounded, token_field};
use crate::body::Action;
use crate::field::{FieldError, FieldErrorCode, JsonPointer};
use crate::recovery::RecoveryCode;
use crate::session::MINUTE_MS;
use crate::totp::Code;

/// How long a sign-in challenge is valid: 5 minutes.
pub const CHALLENGE_TTL_MS: i64 = 5 * MINUTE_MS;

/// How many wrong codes end a challenge.
pub const MAX_CHALLENGE_FAILURES: u32 = 5;

/// How many challenges an account has open at once; a new one beyond it ends the oldest.
pub const MAX_CHALLENGES_PER_USER: usize = 5;

/// How long a step-up counts: 5 minutes.
pub const STEP_UP_MS: i64 = 5 * MINUTE_MS;

/// The longest text of a code of either kind that the endpoints take, in bytes.
pub const MAX_CODE_BYTES: usize = 64;

/// When a step-up made at `stepped_up_at` ends (Unix milliseconds).
#[must_use]
pub const fn step_up_expires_at(stepped_up_at: i64) -> i64 {
    stepped_up_at.saturating_add(STEP_UP_MS)
}

/// Whether a session that stepped up at `stepped_up_at` (`None`: never) has a valid step-up at
/// `now`. The first millisecond counts, the millisecond of [`step_up_expires_at`] does not, and
/// a clock that went back before the step-up does not make it valid.
#[must_use]
pub const fn step_up_active(stepped_up_at: Option<i64>, now: i64) -> bool {
    match stepped_up_at {
        Some(at) => now >= at && now < step_up_expires_at(at),
        None => false,
    }
}

/// Until when a session counts as freshly authenticated at `now` (Unix milliseconds), or `None`
/// when it does not any more. The person proved who they are when the session was created (the
/// password, and the second factor if the account has one) and at every step-up, so the later of
/// the two starts the window of [`STEP_UP_MS`].
#[must_use]
pub fn fresh_until(created_at: i64, stepped_up_at: Option<i64>, now: i64) -> Option<i64> {
    let proof = stepped_up_at.map_or(created_at, |at| at.max(created_at));
    step_up_active(Some(proof), now).then(|| step_up_expires_at(proof))
}

/// What a person types as the second factor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SecondFactor {
    /// The six digits of the authenticator app.
    Totp(Code),
    /// A recovery code.
    Recovery(RecoveryCode),
}

/// Why a text is neither kind of code.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SecondFactorError;

impl fmt::Display for SecondFactorError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("the code is neither six digits from the authenticator app nor a recovery code")
    }
}

impl std::error::Error for SecondFactorError {}

impl SecondFactor {
    /// Sorts what was typed: six digits (spaces ignored) are a code, anything else must be a
    /// recovery code.
    ///
    /// # Errors
    ///
    /// [`SecondFactorError`] when it is neither.
    pub fn parse(text: &str) -> Result<Self, SecondFactorError> {
        Code::parse(text).map_or_else(
            |_not_a_code| {
                RecoveryCode::parse(text)
                    .map(Self::Recovery)
                    .map_err(|_neither| SecondFactorError)
            },
            |code| Ok(Self::Totp(code)),
        )
    }
}

/// The field error of a second-factor text that does not parse.
fn code_field(text: &str, field: &str, errors: &mut Vec<FieldError>) {
    if text.len() > MAX_CODE_BYTES {
        errors.push(FieldError::new(
            JsonPointer::root().key(field),
            FieldErrorCode::InvalidValue,
            format!("{field} must have at most {MAX_CODE_BYTES} bytes"),
        ));
    } else if let Err(error) = SecondFactor::parse(text) {
        errors.push(FieldError::new(
            JsonPointer::root().key(field),
            FieldErrorCode::InvalidValue,
            error.to_string(),
        ));
    }
}

/// `POST /api/v1/auth/login/second-factor`: the second step of a login.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(deny_unknown_fields)]
pub struct SecondFactorLoginRequest {
    /// The challenge the password step answered with.
    pub challenge: String,
    /// The six digits of the authenticator app, or a recovery code.
    #[cfg_attr(feature = "openapi", schema(example = "123456"))]
    pub code: String,
}

impl Action for SecondFactorLoginRequest {
    const REQUIRED: &'static [&'static str] = &["challenge", "code"];
    const OPTIONAL: &'static [&'static str] = &[];

    fn validate(&self) -> Vec<FieldError> {
        let mut errors = Vec::new();
        token_field(&self.challenge, "challenge", &mut errors);
        code_field(&self.code, "code", &mut errors);
        errors
    }
}

/// `POST /api/v1/account/totp/confirm`: the first code from the new authenticator app.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(deny_unknown_fields)]
pub struct TotpConfirmRequest {
    /// The six digits the authenticator app shows now.
    #[cfg_attr(feature = "openapi", schema(example = "123456"))]
    pub code: String,
}

impl Action for TotpConfirmRequest {
    const REQUIRED: &'static [&'static str] = &["code"];
    const OPTIONAL: &'static [&'static str] = &[];

    fn validate(&self) -> Vec<FieldError> {
        let mut errors = Vec::new();
        if let Err(error) = Code::parse(&self.code) {
            errors.push(FieldError::new(
                JsonPointer::root().key("code"),
                FieldErrorCode::InvalidValue,
                error.to_string(),
            ));
        }
        errors
    }
}

/// `POST /api/v1/auth/step-up`: the password again, and the second factor when the account has
/// one.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(deny_unknown_fields)]
pub struct StepUpRequest {
    /// The password of the account.
    pub password: String,
    /// The six digits of the authenticator app, or a recovery code (required when the account
    /// has a second factor).
    #[serde(default)]
    #[cfg_attr(feature = "openapi", schema(example = "123456"))]
    pub code: Option<String>,
}

impl Action for StepUpRequest {
    const REQUIRED: &'static [&'static str] = &["password"];
    const OPTIONAL: &'static [&'static str] = &["code"];

    fn validate(&self) -> Vec<FieldError> {
        let mut errors = Vec::new();
        bounded(&self.password, MAX_PASSWORD_BYTES, "password", &mut errors);
        if let Some(code) = &self.code {
            code_field(code, "code", &mut errors);
        }
        errors
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::body::{BodyError, parse_action};

    const TOKEN: &str = "000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f";

    #[test]
    fn the_numbers_of_the_design() {
        assert_eq!(CHALLENGE_TTL_MS, 300_000);
        assert_eq!(STEP_UP_MS, 300_000);
        assert_eq!(MAX_CHALLENGE_FAILURES, 5);
        assert_eq!(MAX_CHALLENGES_PER_USER, 5);
        assert_eq!(MAX_CODE_BYTES, 64);
    }

    #[test]
    fn a_session_is_fresh_after_its_login_and_after_each_step_up() {
        let created = 1_000_000;
        // The login itself starts the window.
        assert_eq!(
            fresh_until(created, None, created),
            Some(created + STEP_UP_MS)
        );
        assert_eq!(
            fresh_until(created, None, created + STEP_UP_MS - 1),
            Some(created + STEP_UP_MS)
        );
        assert_eq!(fresh_until(created, None, created + STEP_UP_MS), None);
        // A step-up later restarts it; the later of the two counts.
        let stepped = created + 10 * STEP_UP_MS;
        assert_eq!(
            fresh_until(created, Some(stepped), stepped + 5),
            Some(stepped + STEP_UP_MS)
        );
        assert_eq!(
            fresh_until(created, Some(stepped), stepped + STEP_UP_MS),
            None
        );
        assert_eq!(fresh_until(created, Some(stepped), created + 1), None);
        // A step-up mark older than the session (cannot happen) does not shorten the login's.
        assert_eq!(
            fresh_until(created, Some(created - 5), created + 1),
            Some(created + STEP_UP_MS)
        );
        // A clock before the login is not fresh.
        assert_eq!(fresh_until(created, None, created - 1), None);
    }

    #[test]
    fn a_step_up_counts_for_five_minutes() {
        let at = 1_000_000;
        assert_eq!(step_up_expires_at(at), 1_300_000);
        assert!(!step_up_active(None, at));
        assert!(!step_up_active(None, 0));
        assert!(step_up_active(Some(at), at));
        assert!(step_up_active(Some(at), at + 1));
        assert!(step_up_active(Some(at), at + STEP_UP_MS - 1));
        assert!(!step_up_active(Some(at), at + STEP_UP_MS));
        assert!(!step_up_active(Some(at), at + STEP_UP_MS + 1));
        // A clock that went back past the step-up does not revive it.
        assert!(!step_up_active(Some(at), at - 1));
        assert!(!step_up_active(Some(at), i64::MIN));
        // Saturating at the end of time.
        assert_eq!(step_up_expires_at(i64::MAX), i64::MAX);
        assert!(!step_up_active(Some(i64::MAX), i64::MAX));
        assert!(step_up_active(Some(i64::MAX - 1), i64::MAX - 1));
    }

    #[test]
    fn the_two_kinds_of_code_are_told_apart() {
        assert_eq!(
            SecondFactor::parse("123456"),
            Ok(SecondFactor::Totp(Code::parse("123456").unwrap()))
        );
        assert_eq!(
            SecondFactor::parse("123 456"),
            Ok(SecondFactor::Totp(Code::parse("123456").unwrap()))
        );
        assert_eq!(
            SecondFactor::parse("aaaq-eaye-auda-ocaj"),
            Ok(SecondFactor::Recovery(
                RecoveryCode::parse("AAAQEAYEAUDAOCAJ").unwrap()
            ))
        );
        for refused in [
            "",
            "12345",
            "1234567",
            "AAAQ-EAYE",
            "not a code",
            "0000000000000000",
        ] {
            assert_eq!(
                SecondFactor::parse(refused),
                Err(SecondFactorError),
                "{refused:?}"
            );
        }
        assert_eq!(
            SecondFactorError.to_string(),
            "the code is neither six digits from the authenticator app nor a recovery code"
        );
    }

    fn pointers(errors: &[FieldError]) -> Vec<String> {
        errors
            .iter()
            .map(|error| error.pointer.to_string())
            .collect()
    }

    #[test]
    fn the_login_request_checks_the_challenge_and_the_code() {
        let ok: SecondFactorLoginRequest =
            parse_action(format!(r#"{{"challenge":"{TOKEN}","code":"123456"}}"#).as_bytes())
                .unwrap();
        assert_eq!(ok.code, "123456");
        let recovery = SecondFactorLoginRequest {
            challenge: TOKEN.to_owned(),
            code: "AAAQ-EAYE-AUDA-OCAJ".to_owned(),
        };
        assert_eq!(recovery.validate(), vec![]);
        let bad = SecondFactorLoginRequest {
            challenge: "short".to_owned(),
            code: "12".to_owned(),
        };
        assert_eq!(pointers(&bad.validate()), ["/challenge", "/code"]);
        let long = SecondFactorLoginRequest {
            challenge: TOKEN.to_owned(),
            code: "1".repeat(MAX_CODE_BYTES + 1),
        };
        let errors = long.validate();
        assert_eq!(pointers(&errors), ["/code"]);
        assert_eq!(errors[0].detail, "code must have at most 64 bytes");
        let at_the_limit = SecondFactorLoginRequest {
            challenge: TOKEN.to_owned(),
            code: " ".repeat(MAX_CODE_BYTES),
        };
        let errors = at_the_limit.validate();
        assert_eq!(
            errors[0].detail,
            "the code is neither six digits from the authenticator app nor a recovery code"
        );
        let Err(BodyError::Invalid(errors)) =
            parse_action::<SecondFactorLoginRequest>(br#"{"code":"123456"}"#)
        else {
            panic!("a missing challenge is refused");
        };
        assert_eq!(pointers(&errors), ["/challenge"]);
        assert!(
            parse_action::<SecondFactorLoginRequest>(br#"{"challenge":"x","code":"1","a":1}"#)
                .is_err()
        );
    }

    #[test]
    fn the_confirm_request_takes_only_a_totp_code() {
        let ok = TotpConfirmRequest {
            code: "123 456".to_owned(),
        };
        assert_eq!(ok.validate(), vec![]);
        // A recovery code does not confirm an authenticator.
        let recovery = TotpConfirmRequest {
            code: "AAAQ-EAYE-AUDA-OCAJ".to_owned(),
        };
        let errors = recovery.validate();
        assert_eq!(pointers(&errors), ["/code"]);
        assert_eq!(errors[0].detail, "a code is 6 digits");
        let parsed: TotpConfirmRequest = parse_action(br#"{"code":"123456"}"#).unwrap();
        assert_eq!(parsed.code, "123456");
        assert!(parse_action::<TotpConfirmRequest>(b"{}").is_err());
    }

    #[test]
    fn the_step_up_request_has_an_optional_code() {
        let without: StepUpRequest = parse_action(br#"{"password":"secret"}"#).unwrap();
        assert_eq!(without.code, None);
        assert_eq!(without.validate(), vec![]);
        let with: StepUpRequest =
            parse_action(br#"{"password":"secret","code":"123456"}"#).unwrap();
        assert_eq!(with.code.as_deref(), Some("123456"));
        let recovery = StepUpRequest {
            password: "secret".to_owned(),
            code: Some("aaaq-eaye-auda-ocaj".to_owned()),
        };
        assert_eq!(recovery.validate(), vec![]);
        let bad = StepUpRequest {
            password: String::new(),
            code: Some("nope".to_owned()),
        };
        assert_eq!(pointers(&bad.validate()), ["/password", "/code"]);
        let long = StepUpRequest {
            password: "x".repeat(MAX_PASSWORD_BYTES + 1),
            code: None,
        };
        assert_eq!(pointers(&long.validate()), ["/password"]);
        assert!(parse_action::<StepUpRequest>(br#"{"code":"123456"}"#).is_err());
    }
}
