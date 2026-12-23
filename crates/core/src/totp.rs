//! Time-based one-time passwords (TOTP, RFC 6238) for the second factor (A-05, SPEC 6, ADR 0020).
//!
//! - A [`Secret`] is 20 random bytes (160 bits, the size RFC 4226 recommends) that the app takes
//!   from the operating system's random source; its text form is 32 base32 symbols
//!   ([`crate::base32`]), which is what authenticator apps take. `Debug` is redacted.
//! - A [`Code`] is six decimal digits: HMAC-SHA1 of the time step (30 seconds) truncated as in
//!   RFC 4226. SHA-1 is not a choice: the authenticator apps that exist implement SHA-1 (many
//!   ignore the `algorithm` parameter of the key URI). HMAC-SHA1 does not depend on the collision
//!   resistance of SHA-1, which is what is broken; ADR 0020 records the decision and
//!   `scripts/ci/check_crypto.py` lists the one call site.
//! - [`verify`] accepts the code of the current step and of one step before and after
//!   ([`DRIFT_STEPS`], a clock that is off by up to 30 seconds), and **only a step later than the
//!   last one accepted** for the account, so a code that was used once is never accepted again,
//!   not in its own window and not in the next one (RFC 6238, section 5.2). The caller stores the
//!   step this returns. Where several steps of the window give the same code the latest one counts.
//! - [`provisioning_uri`] is the `otpauth://` URI (Key URI Format of Google Authenticator) that
//!   the client turns into a QR code.
//!
//! Everything here is pure: the time is an argument, and the randomness is the caller's.

use std::fmt;

use hmac::{Hmac, KeyInit, Mac};
use zeroize::{Zeroize, Zeroizing};

use crate::base32;
use crate::token::constant_time_eq;

/// HMAC-SHA1, the one keyed hash of TOTP (RFC 6238, section 1.2).
type HmacSha1 = Hmac<sha1::Sha1>;

/// Bytes in a secret: 160 bits.
pub const SECRET_BYTES: usize = 20;

/// Symbols in the text form of a secret.
pub const SECRET_TEXT_LEN: usize = 32;

/// Digits in a code.
pub const DIGITS: usize = 6;

/// Seconds in a time step.
pub const PERIOD_SECS: i64 = 30;

/// How many steps before and after the current one still count.
pub const DRIFT_STEPS: i64 = 1;

/// The longest text [`Code::parse`] looks at, in bytes: a code with spaces between its digits
/// fits; anything longer is no code and costs no work.
pub const MAX_INPUT_LEN: usize = 16;

/// Ten to the power of [`DIGITS`].
const MODULUS: u32 = 1_000_000;

/// The block size of SHA-1 in bytes: the key of an HMAC is padded with zeros to it, which does
/// not change the result for a shorter key.
const BLOCK_BYTES: usize = 64;

/// A TOTP secret. Its bytes are overwritten when it is dropped.
#[derive(Clone)]
pub struct Secret([u8; SECRET_BYTES]);

/// Why a text is not a secret.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SecretError;

impl fmt::Display for SecretError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "a secret is {SECRET_TEXT_LEN} base32 symbols")
    }
}

impl std::error::Error for SecretError {}

impl Secret {
    /// Wraps random bytes. The caller is responsible for the randomness.
    #[must_use]
    pub const fn from_bytes(bytes: [u8; SECRET_BYTES]) -> Self {
        Self(bytes)
    }

    /// Parses the text form: exactly [`SECRET_TEXT_LEN`] upper-case base32 symbols.
    ///
    /// # Errors
    ///
    /// [`SecretError`] for any other text.
    pub fn parse(text: &str) -> Result<Self, SecretError> {
        if text.len() != SECRET_TEXT_LEN {
            return Err(SecretError);
        }
        let bytes = Zeroizing::new(base32::decode(text).ok_or(SecretError)?);
        <[u8; SECRET_BYTES]>::try_from(bytes.as_slice())
            .map(Self)
            .map_err(|_wrong| SecretError)
    }

    /// The text form (32 base32 symbols). This exposes the secret.
    #[must_use]
    pub fn to_base32(&self) -> String {
        base32::encode(&self.0)
    }
}

impl Drop for Secret {
    fn drop(&mut self) {
        self.0.zeroize();
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secret(<redacted>)")
    }
}

/// A code: [`DIGITS`] decimal digits.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Code(u32);

/// Why a text is not a code.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CodeError;

impl fmt::Display for CodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "a code is {DIGITS} digits")
    }
}

impl std::error::Error for CodeError {}

impl Code {
    /// Parses what a person types: [`DIGITS`] ASCII digits, spaces ignored (an app shows
    /// `123 456`).
    ///
    /// # Errors
    ///
    /// [`CodeError`] for any other text, also for one longer than [`MAX_INPUT_LEN`] bytes.
    pub fn parse(text: &str) -> Result<Self, CodeError> {
        if text.len() > MAX_INPUT_LEN {
            return Err(CodeError);
        }
        let digits: Vec<u8> = text.bytes().filter(|byte| *byte != b' ').collect();
        if digits.len() != DIGITS || !digits.iter().all(u8::is_ascii_digit) {
            return Err(CodeError);
        }
        Ok(Self(digits.iter().fold(0_u32, |acc, digit| {
            acc.wrapping_mul(10)
                .wrapping_add(u32::from(digit.wrapping_sub(b'0')))
        })))
    }

    /// The number the digits spell (below 10^[`DIGITS`]).
    #[must_use]
    pub const fn value(self) -> u32 {
        self.0
    }
}

impl fmt::Display for Code {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:0width$}", self.0, width = DIGITS)
    }
}

impl fmt::Debug for Code {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Code(<redacted>)")
    }
}

/// The time step of a Unix time in seconds: 30 seconds per step, so steps before 1970 are
/// negative.
#[must_use]
pub const fn step_at(unix_secs: i64) -> i64 {
    unix_secs.div_euclid(PERIOD_SECS)
}

/// The code of `secret` for the counter `step` (HOTP, RFC 4226, with HMAC-SHA1 and six digits).
#[must_use]
pub fn code_at(secret: &Secret, step: u64) -> Code {
    let mut key = [0_u8; BLOCK_BYTES];
    for (slot, byte) in key.iter_mut().zip(secret.0) {
        *slot = byte;
    }
    let mut mac = HmacSha1::new(&key.into());
    mac.update(&step.to_be_bytes());
    let digest: [u8; 20] = mac.finalize().into_bytes().into();
    // Dynamic truncation (RFC 4226, section 5.3): the low nibble of the last byte says where
    // the four bytes are, the top bit of the first is dropped.
    let offset = digest.last().map_or(0, |byte| usize::from(byte & 0x0f));
    let mut word = [0_u8; 4];
    for (slot, byte) in word.iter_mut().zip(digest.iter().skip(offset)) {
        *slot = *byte;
    }
    let truncated = u32::from_be_bytes(word) & 0x7fff_ffff;
    Code(truncated % MODULUS)
}

/// Checks `submitted` against the steps around `now_secs`.
///
/// Returns the step the code belongs to when it is one of the steps `now - DRIFT_STEPS` to
/// `now + DRIFT_STEPS` and later than `last_step` (the last step accepted for the account, if
/// any): store it as the new last step. `None` means the code is wrong, outside the window, or
/// was used already. All steps of the window are computed and compared in constant time, so the
/// answer takes the same time whichever of them matched.
#[must_use]
pub fn verify(
    secret: &Secret,
    now_secs: i64,
    submitted: Code,
    last_step: Option<i64>,
) -> Option<i64> {
    let now_step = step_at(now_secs);
    let mut matched: Option<i64> = None;
    for offset in -DRIFT_STEPS..=DRIFT_STEPS {
        let step = now_step.saturating_add(offset);
        let Ok(counter) = u64::try_from(step) else {
            continue;
        };
        let expected = code_at(secret, counter);
        if constant_time_eq(&expected.0.to_be_bytes(), &submitted.0.to_be_bytes()) {
            matched = Some(step);
        }
    }
    matched.filter(|step| last_step.is_none_or(|last| *step > last))
}

/// A URI component with everything but the unreserved characters of RFC 3986 percent-encoded.
fn component(text: &str) -> String {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            out.push(char::from(byte));
        } else {
            out.push('%');
            out.push(char::from(
                *HEX.get(usize::from(byte >> 4)).unwrap_or(&b'0'),
            ));
            out.push(char::from(
                *HEX.get(usize::from(byte & 0x0f)).unwrap_or(&b'0'),
            ));
        }
    }
    out
}

/// The `otpauth://` URI that provisions `secret` in an authenticator app as the account
/// `account` of `issuer` (the Key URI Format): the app lists it as `issuer (account)`.
#[must_use]
pub fn provisioning_uri(issuer: &str, account: &str, secret: &Secret) -> String {
    let issuer = component(issuer);
    format!(
        "otpauth://totp/{issuer}:{}?secret={}&issuer={issuer}&algorithm=SHA1&digits={DIGITS}&period={PERIOD_SECS}",
        component(account),
        secret.to_base32(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The key of the vectors of RFC 4226 and RFC 6238: the ASCII digits 1234567890 twice.
    fn rfc() -> Secret {
        Secret::from_bytes(*b"12345678901234567890")
    }

    fn code(value: u32) -> Code {
        Code(value)
    }

    #[test]
    fn the_hotp_vectors_of_rfc_4226() {
        // Appendix D, counters 0 to 9.
        let expected = [
            755_224, 287_082, 359_152, 969_429, 338_314, 254_676, 287_922, 162_583, 399_871,
            520_489,
        ];
        for (counter, value) in (0_u64..).zip(expected) {
            assert_eq!(code_at(&rfc(), counter).value(), value, "{counter}");
        }
    }

    #[test]
    fn the_totp_vectors_of_rfc_6238() {
        // Appendix B, SHA-1: the last six of the eight digits (the truncation is the same).
        let vectors = [
            (59, 1, 287_082),
            (1_111_111_109, 37_037_036, 81_804),
            (1_111_111_111, 37_037_037, 50_471),
            (1_234_567_890, 41_152_263, 5_924),
            (2_000_000_000, 66_666_666, 279_037),
            (20_000_000_000, 666_666_666, 353_130),
        ];
        for (time, step, value) in vectors {
            assert_eq!(step_at(time), step, "{time}");
            assert_eq!(code_at(&rfc(), step.try_into().unwrap()).value(), value);
            assert_eq!(
                verify(&rfc(), time, code(value), None),
                Some(step),
                "{time}"
            );
        }
    }

    #[test]
    fn steps_are_thirty_seconds_long() {
        assert_eq!(PERIOD_SECS, 30);
        assert_eq!(step_at(0), 0);
        assert_eq!(step_at(29), 0);
        assert_eq!(step_at(30), 1);
        assert_eq!(step_at(59), 1);
        assert_eq!(step_at(60), 2);
        assert_eq!(step_at(-1), -1);
        assert_eq!(step_at(-30), -1);
        assert_eq!(step_at(-31), -2);
        assert_eq!(step_at(i64::MAX), i64::MAX / 30);
    }

    /// The code of the step `step` of the test key.
    fn at(step: i64) -> Code {
        code_at(&rfc(), u64::try_from(step).unwrap())
    }

    #[test]
    fn the_window_is_one_step_either_way() {
        // Time 3000 s is the step 100: 99, 100 and 101 count, 98 and 102 do not.
        let now = 3000;
        assert_eq!(DRIFT_STEPS, 1);
        for (step, accepted) in [
            (97, false),
            (98, false),
            (99, true),
            (100, true),
            (101, true),
            (102, false),
            (103, false),
        ] {
            assert_eq!(
                verify(&rfc(), now, at(step), None),
                accepted.then_some(step),
                "{step}"
            );
        }
        // The window moves with the time: at 3029 s it is still step 100, at 3030 s step 101.
        assert_eq!(verify(&rfc(), 3029, at(99), None), Some(99));
        assert_eq!(verify(&rfc(), 3030, at(99), None), None);
        // At 2999 s the step is 99: the window is 98 to 100.
        assert_eq!(verify(&rfc(), 2999, at(100), None), Some(100));
        assert_eq!(verify(&rfc(), 2999, at(101), None), None);
        assert_eq!(verify(&rfc(), 2999, at(97), None), None);
    }

    #[test]
    fn a_code_that_was_used_is_not_accepted_again() {
        let now = 3000;
        // Step 100 was accepted: its code is refused in the same window and the next one, a
        // later step is fine, an earlier one is not.
        for time in [3000, 3029, 3030, 3059] {
            assert_eq!(verify(&rfc(), time, at(100), Some(100)), None, "{time}");
        }
        assert_eq!(verify(&rfc(), now, at(101), Some(100)), Some(101));
        assert_eq!(verify(&rfc(), now, at(99), Some(100)), None);
        assert_eq!(verify(&rfc(), now, at(99), Some(98)), Some(99));
        assert_eq!(verify(&rfc(), now, at(99), Some(99)), None);
        // Nothing accepted yet: the first code works.
        assert_eq!(verify(&rfc(), now, at(100), None), Some(100));
        // A last step after every step of the window refuses everything.
        for step in 99..=101 {
            assert_eq!(verify(&rfc(), now, at(step), Some(101)), None);
        }
    }

    #[test]
    fn the_start_of_the_epoch_has_no_step_before_it() {
        // At time 0 the window would reach step -1, which does not exist.
        assert_eq!(verify(&rfc(), 0, at(0), None), Some(0));
        assert_eq!(verify(&rfc(), 0, at(1), None), Some(1));
        assert_eq!(verify(&rfc(), 29, at(0), None), Some(0));
        assert_eq!(verify(&rfc(), 30, at(0), None), Some(0));
        assert_eq!(verify(&rfc(), 60, at(0), None), None);
        // Before 1970 nothing verifies (no counter), and nothing panics.
        assert_eq!(verify(&rfc(), -100, at(0), None), None);
        assert_eq!(verify(&rfc(), i64::MIN, at(0), None), None);
        assert_eq!(verify(&rfc(), i64::MAX, at(0), None), None);
    }

    #[test]
    fn a_wrong_code_never_verifies() {
        let now = 3000;
        let right = [at(99).value(), at(100).value(), at(101).value()];
        for value in [0, 1, 123_456, 999_999] {
            if !right.contains(&value) {
                assert_eq!(verify(&rfc(), now, code(value), None), None, "{value}");
            }
        }
        // Another key gives other codes.
        let other = Secret::from_bytes([7; SECRET_BYTES]);
        assert_ne!(code_at(&other, 100).value(), at(100).value());
        assert_eq!(verify(&other, now, at(100), None), None);
    }

    #[test]
    fn codes_have_six_digits_with_leading_zeros() {
        assert_eq!(code(81_804).to_string(), "081804");
        assert_eq!(code(5_924).to_string(), "005924");
        assert_eq!(code(0).to_string(), "000000");
        assert_eq!(code(999_999).to_string(), "999999");
        assert_eq!(DIGITS, 6);
        assert_eq!(MODULUS, 1_000_000);
        for step in 0..200 {
            assert!(code_at(&rfc(), step).value() < MODULUS);
        }
    }

    #[test]
    fn a_code_is_parsed_from_what_a_person_types() {
        for (text, value) in [
            ("000000", 0),
            ("081804", 81_804),
            ("123456", 123_456),
            ("123 456", 123_456),
            (" 123456 ", 123_456),
            ("1 2 3 4 5 6", 123_456),
            ("999999", 999_999),
        ] {
            assert_eq!(Code::parse(text), Ok(code(value)), "{text:?}");
            assert_eq!(Code::parse(text).unwrap().value(), value);
        }
        for refused in [
            "",
            "12345",
            "1234567",
            "12345a",
            "12-456",
            "１２３４５６",
            "+12345",
            "123\t456",
            "1234 5",
            "12 34",
            "                ",
            "0 0 0 0 0 0 0 0 0",
        ] {
            assert_eq!(Code::parse(refused), Err(CodeError), "{refused:?}");
        }
        // The input is bounded before any work: 16 bytes at most.
        assert_eq!(MAX_INPUT_LEN, 16);
        assert_eq!(Code::parse("1 2 3 4 5 6 7 8 9"), Err(CodeError));
        assert_eq!(
            Code::parse(&format!("{}123456", " ".repeat(10))),
            Ok(code(123_456))
        );
        assert_eq!(
            Code::parse(&format!("{}123456", " ".repeat(11))),
            Err(CodeError)
        );
        assert_eq!(CodeError.to_string(), "a code is 6 digits");
    }

    #[test]
    fn a_secret_has_one_text_form() {
        let secret = rfc();
        assert_eq!(secret.to_base32(), "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ");
        assert_eq!(secret.to_base32().len(), SECRET_TEXT_LEN);
        let back = Secret::parse("GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ").unwrap();
        assert_eq!(back.0, secret.0);
        for refused in [
            "",
            "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJ",   // 31
            "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQA", // 33
            "gezdgnbvgy3tqojqgezdgnbvgy3tqojq",  // lower case
            "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJ1",  // not in the alphabet
            "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJ=",  // padding
        ] {
            assert_eq!(
                Secret::parse(refused).map(|s| s.0),
                Err(SecretError),
                "{refused:?}"
            );
        }
        assert_eq!(SecretError.to_string(), "a secret is 32 base32 symbols");
        // 32 symbols are 160 bits with no spare bits, so any 32 symbols are a secret.
        assert!(Secret::parse(&"7".repeat(32)).is_ok());
    }

    #[test]
    fn debug_output_hides_the_secret_and_the_code() {
        assert_eq!(format!("{:?}", rfc()), "Secret(<redacted>)");
        assert_eq!(format!("{:?}", code(123_456)), "Code(<redacted>)");
    }

    #[test]
    fn the_provisioning_uri() {
        let uri = provisioning_uri("app.example.com", "alice", &rfc());
        assert_eq!(
            uri,
            "otpauth://totp/app.example.com:alice?secret=GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ\
             &issuer=app.example.com&algorithm=SHA1&digits=6&period=30"
        );
        // Everything but the unreserved characters is percent-encoded, in the label and the
        // issuer alike, so a name cannot add a parameter.
        let uri = provisioning_uri("a b&c=d", "x@y/z?#:é", &rfc());
        assert_eq!(
            uri,
            "otpauth://totp/a%20b%26c%3Dd:x%40y%2Fz%3F%23%3A%C3%A9?secret=GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ\
             &issuer=a%20b%26c%3Dd&algorithm=SHA1&digits=6&period=30"
        );
        assert_eq!(component("AZaz09-._~"), "AZaz09-._~");
        assert_eq!(component(" "), "%20");
        assert_eq!(component("\u{7f}\u{ff}"), "%7F%C3%BF");
        assert_eq!(component(""), "");
    }
}
