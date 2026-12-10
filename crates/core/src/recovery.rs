//! Recovery codes for the second factor (A-05, SPEC 6, ADR 0020).
//!
//! A person who loses the authenticator app signs in with a recovery code. An account gets
//! [`COUNT`] of them when its second factor is switched on and again whenever it asks for new
//! ones (which voids the old set). A [`RecoveryCode`] is 80 random bits, written as 16 base32
//! symbols in four groups (`ABCD-EFGH-IJKL-MNOP`; the alphabet has no `0`, `1`, `8` or `9`, so
//! the usual mix-ups cannot happen). 80 bits are far beyond what an online guess (the sign-in
//! throttles of `app`) can reach. Offline, the database stores for each code a fresh random
//! [`SALT_BYTES`]-byte salt and a SHA-256 over domain, salt and code (ADR 0020 addendum, #284):
//! the salt makes every code its own 2^80 search with no shared table, and the entropy, not an
//! iteration count, is what carries the cost, so a password hash would only slow down the one
//! request of a person who has lost their phone.
//!
//! The text a person types is normalised ([`RecoveryCode::parse`]): case, spaces and hyphens do
//! not matter. This crate does no I/O, so it never creates a code: `app` fills the bytes from the
//! operating system's random source.

use std::fmt;

use crate::base32;

/// How many codes a set has.
pub const COUNT: usize = 10;

/// Random bytes in a code: 80 bits.
pub const CODE_BYTES: usize = 10;

/// Random bytes of the salt stored with each code (128 bits; NIST SP 800-63B asks for at
/// least 32). The database stores it next to the hash; `app` fills it from the random source.
pub const SALT_BYTES: usize = 16;

/// Symbols in a code without its hyphens.
pub const CODE_SYMBOLS: usize = 16;

/// Symbols in a group.
const GROUP: usize = 4;

/// The longest text [`RecoveryCode::parse`] looks at, in bytes (the code, its three hyphens, and
/// room for spaces); longer input is no code and costs no work.
pub const MAX_INPUT_LEN: usize = 32;

/// One recovery code.
#[derive(Clone, PartialEq, Eq)]
pub struct RecoveryCode([u8; CODE_BYTES]);

/// Why a text is not a recovery code.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RecoveryCodeError;

impl fmt::Display for RecoveryCodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "a recovery code is {CODE_SYMBOLS} letters and digits in groups of {GROUP}, like ABCD-EFGH-IJKL-MNOP"
        )
    }
}

impl std::error::Error for RecoveryCodeError {}

impl RecoveryCode {
    /// Wraps random bytes. The caller is responsible for the randomness.
    #[must_use]
    pub const fn from_bytes(bytes: [u8; CODE_BYTES]) -> Self {
        Self(bytes)
    }

    /// The bytes behind the code (what the database hashes). Different codes have different
    /// bytes, and the same code always the same.
    #[must_use]
    pub const fn as_bytes(&self) -> &[u8; CODE_BYTES] {
        &self.0
    }

    /// The text form shown once to the person: four groups of four symbols. This exposes the
    /// secret.
    #[must_use]
    pub fn to_text(&self) -> String {
        let symbols = base32::encode(&self.0);
        let mut out = String::with_capacity(CODE_SYMBOLS.saturating_add(CODE_SYMBOLS / GROUP));
        for (index, symbol) in symbols.chars().enumerate() {
            if index > 0 && index % GROUP == 0 {
                out.push('-');
            }
            out.push(symbol);
        }
        out
    }

    /// Parses what a person types: [`CODE_SYMBOLS`] base32 symbols in any case, with spaces and
    /// hyphens anywhere.
    ///
    /// # Errors
    ///
    /// [`RecoveryCodeError`] for any other text, also for one longer than [`MAX_INPUT_LEN`] bytes.
    pub fn parse(text: &str) -> Result<Self, RecoveryCodeError> {
        if text.len() > MAX_INPUT_LEN {
            return Err(RecoveryCodeError);
        }
        let symbols: String = text
            .chars()
            .filter(|character| !matches!(character, ' ' | '-'))
            .map(|character| character.to_ascii_uppercase())
            .collect();
        if symbols.len() != CODE_SYMBOLS {
            return Err(RecoveryCodeError);
        }
        let bytes = base32::decode(&symbols).ok_or(RecoveryCodeError)?;
        <[u8; CODE_BYTES]>::try_from(bytes)
            .map(Self)
            .map_err(|_wrong| RecoveryCodeError)
    }
}

impl fmt::Debug for RecoveryCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("RecoveryCode(<redacted>)")
    }
}

/// A set of codes made from random bytes: one chunk of [`CODE_BYTES`] per code.
#[must_use]
pub fn set_from(random: &[[u8; CODE_BYTES]; COUNT]) -> Vec<RecoveryCode> {
    random
        .iter()
        .copied()
        .map(RecoveryCode::from_bytes)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn code(first: u8) -> RecoveryCode {
        let mut bytes = [0_u8; CODE_BYTES];
        for (value, slot) in (first..).zip(bytes.iter_mut()) {
            *slot = value;
        }
        RecoveryCode::from_bytes(bytes)
    }

    #[test]
    fn the_numbers_of_the_design() {
        assert_eq!(COUNT, 10);
        assert_eq!(CODE_BYTES, 10);
        assert_eq!(CODE_SYMBOLS, 16);
        assert_eq!(CODE_BYTES * 8, 80);
        assert_eq!(CODE_SYMBOLS * 5, CODE_BYTES * 8);
        assert_eq!(MAX_INPUT_LEN, 32);
        // 128 bits of salt, far above the 32 bits NIST SP 800-63B asks for.
        assert_eq!(SALT_BYTES, 16);
    }

    #[test]
    fn the_text_form_is_four_groups_of_four() {
        assert_eq!(
            RecoveryCode::from_bytes([0; CODE_BYTES]).to_text(),
            "AAAA-AAAA-AAAA-AAAA"
        );
        assert_eq!(
            RecoveryCode::from_bytes([255; CODE_BYTES]).to_text(),
            "7777-7777-7777-7777"
        );
        assert_eq!(code(0).to_text(), "AAAQ-EAYE-AUDA-OCAJ");
        assert_eq!(code(0).as_bytes(), &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9]);
        for first in 0..50 {
            let text = code(first).to_text();
            assert_eq!(text.len(), 19);
            assert_eq!(text.matches('-').count(), 3);
            assert!(text.split('-').all(|group| group.len() == 4));
        }
    }

    #[test]
    fn typed_text_is_normalised() {
        let wanted = code(0);
        for typed in [
            "AAAQ-EAYE-AUDA-OCAJ",
            "aaaq-eaye-auda-ocaj",
            "AAAQEAYEAUDAOCAJ",
            "aaaq eaye auda ocaj",
            " AAAQ - EAYE - AUDA - OCAJ ",
            "A-A-A-Q-E-A-Y-E-A-U-D-A-O-C-A-J",
            "AaAq-EaYe-AuDa-OcAj",
        ] {
            assert_eq!(RecoveryCode::parse(typed), Ok(wanted.clone()), "{typed:?}");
        }
    }

    #[test]
    fn other_text_is_not_a_recovery_code() {
        for refused in [
            "",
            "AAAQ-EAYE-AUDA-OCA",   // 15 symbols
            "AAAQ-EAYE-AUDA-OCAJA", // 17 symbols
            "AAAQ-EAYE-AUDA-OCA1",  // 1 is not in the alphabet
            "AAAQ-EAYE-AUDA-OCA0",
            "AAAQ-EAYE-AUDA-OCA8",
            "AAAQ-EAYE-AUDA-OCA=",
            "AAAQ_EAYE_AUDA_OCAJ",
            "AAAQ-EAYE-AUDA-OCA\u{c9}",
            "123456",
            "ＡＡＡＱＥＡＹＥＡＵＤＡＯＣＡＪ",
        ] {
            assert_eq!(
                RecoveryCode::parse(refused),
                Err(RecoveryCodeError),
                "{refused:?}"
            );
        }
        // Bounded before any work: the longest text that still counts is 32 bytes.
        let spaced = format!("{}AAAQEAYEAUDAOCAJ", " ".repeat(16));
        assert_eq!(spaced.len(), MAX_INPUT_LEN);
        assert_eq!(RecoveryCode::parse(&spaced), Ok(code(0)));
        assert_eq!(
            RecoveryCode::parse(&format!(" {spaced}")),
            Err(RecoveryCodeError)
        );
        assert!(
            RecoveryCodeError
                .to_string()
                .starts_with("a recovery code is 16 letters and digits in groups of 4")
        );
    }

    #[test]
    fn a_set_is_ten_codes_from_ten_chunks() {
        let mut random = [[0_u8; CODE_BYTES]; COUNT];
        for (index, chunk) in (0_u8..).zip(random.iter_mut()) {
            *chunk = [index; CODE_BYTES];
        }
        let set = set_from(&random);
        assert_eq!(set.len(), COUNT);
        for (index, code) in (0_u8..).zip(&set) {
            assert_eq!(code.as_bytes(), &[index; CODE_BYTES]);
        }
    }

    #[test]
    fn debug_output_hides_the_code() {
        assert_eq!(format!("{:?}", code(3)), "RecoveryCode(<redacted>)");
    }
}
