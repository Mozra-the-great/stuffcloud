//! The cookie of a visitor who gave the right password of a site (H-19, ADR 0060).
//!
//! It is a [`Token`], so it has one text form and its reader is the one of every other cookie: 8 bytes say when it ends
//! (Unix seconds), 24 bytes are an HMAC-SHA256, cut to 192 bits, over the end, the version of the password and the
//! host. The version is 16 random bytes that are new with every password, so a cookie counts for one password of one
//! site. An older copy of the database brings an old password back with its version; what ends the cookies then is that
//! `app` makes new keys when it notices the restore (ADR 0060, decision 5). Nothing about the visitor is in it.
//!
//! Pure: the key and the time are arguments.

use std::fmt;

use hmac::{Hmac, KeyInit, Mac};
use sha2::Sha256;
use zeroize::Zeroizing;

use crate::cookie::{HostCookie, SameSite};
use crate::token::{TOKEN_BYTES, Token, constant_time_eq};

/// The one cookie of `edge`. `Lax`: a link to the site keeps the visitor in.
pub const PASS_COOKIE: HostCookie = match HostCookie::new("__Host-stuffcloud-site", SameSite::Lax) {
    Some(cookie) => cookie,
    None => unreachable!(),
};

/// How long a pass counts, in seconds: 12 hours.
pub const PASS_SECONDS: u32 = 12 * 60 * 60;

/// Bytes in a key.
pub const KEY_BYTES: usize = 32;

/// Bytes in the version of a password.
pub const VERSION_BYTES: usize = 16;

/// The block size of SHA-256: the key of an HMAC is padded with zeros to it, which does not change the result.
const BLOCK_BYTES: usize = 64;

/// Bytes that say when a pass ends.
const END_BYTES: usize = 8;

/// Keeps this use of a key apart from any other.
const CONTEXT: &[u8] = b"stuffcloud site pass 1\0";

/// A key that signs passes. Overwritten when it is dropped, and not shown by `Debug`.
#[derive(Clone, PartialEq, Eq)]
pub struct PassKey(Zeroizing<[u8; KEY_BYTES]>);

impl PassKey {
    /// Wraps random bytes. The caller is responsible for the randomness.
    #[must_use]
    pub fn new(bytes: [u8; KEY_BYTES]) -> Self {
        Self(Zeroizing::new(bytes))
    }

    /// The bytes, for the file that `edge` reads.
    #[must_use]
    pub fn as_bytes(&self) -> &[u8; KEY_BYTES] {
        &self.0
    }
}

impl fmt::Debug for PassKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("PassKey(<redacted>)")
    }
}

/// Which password of a site: random bytes, new with every password.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PasswordVersion(pub [u8; VERSION_BYTES]);

/// The pass of `host` that ends at `end`.
fn pass(key: &PassKey, host: &str, version: &PasswordVersion, end: [u8; END_BYTES]) -> Token {
    let mut padded = Zeroizing::new([0_u8; BLOCK_BYTES]);
    for (slot, byte) in padded.iter_mut().zip(key.0.iter()) {
        *slot = *byte;
    }
    let mut mac = Hmac::<Sha256>::new(&(*padded).into());
    // Only the last part has no fixed length, so no two inputs give the same bytes.
    for part in [CONTEXT, &end, &version.0, host.as_bytes()] {
        mac.update(part);
    }
    let mut bytes = [0_u8; TOKEN_BYTES];
    for (slot, byte) in bytes
        .iter_mut()
        .zip(end.into_iter().chain(mac.finalize().into_bytes()))
    {
        *slot = byte;
    }
    Token::from_bytes(bytes)
}

/// A pass for the site `host` with this password, from `now` (Unix seconds) on for [`PASS_SECONDS`].
#[must_use]
pub fn issue(key: &PassKey, host: &str, version: &PasswordVersion, now: i64) -> Token {
    let end = now.saturating_add(i64::from(PASS_SECONDS));
    pass(key, host, version, end.to_be_bytes())
}

/// Whether the value of the cookie is a pass for `host` with this password, signed with one of `keys` and not over at
/// `now`. One that ends later than any pass made now is refused too: the clock was wrong when it was made.
#[must_use]
pub fn is_valid(
    keys: &[PassKey],
    cookie: &[u8],
    host: &str,
    version: &PasswordVersion,
    now: i64,
) -> bool {
    let Ok(token) = Token::parse(cookie) else {
        return false;
    };
    let Some(end) = token.as_bytes().first_chunk::<END_BYTES>() else {
        return false;
    };
    let left = i64::from_be_bytes(*end).saturating_sub(now);
    (1..=i64::from(PASS_SECONDS)).contains(&left)
        && keys.iter().any(|key| {
            constant_time_eq(pass(key, host, version, *end).as_bytes(), token.as_bytes())
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOST: &str = "holiday.example.org";
    const NOW: i64 = 1_800_000_000;

    fn key(byte: u8) -> PassKey {
        PassKey::new([byte; KEY_BYTES])
    }

    fn version(byte: u8) -> PasswordVersion {
        PasswordVersion([byte; VERSION_BYTES])
    }

    fn counts(cookie: &Token, keys: &[PassKey], host: &str, byte: u8, now: i64) -> bool {
        is_valid(keys, cookie.to_hex().as_bytes(), host, &version(byte), now)
    }

    /// Computed apart from this code, with `hmac` of Python.
    #[test]
    fn the_signature_is_the_documented_one() {
        assert_eq!(
            issue(&key(7), HOST, &version(9), NOW).to_hex(),
            "000000006b4a7ac065075cb564e1ab99177edc7c6adde303d5d82af0f21d62ed"
        );
    }

    #[test]
    fn a_pass_counts_for_its_time() {
        let made = issue(&key(1), HOST, &version(2), NOW);
        let keys = [key(1)];
        let end = NOW + 43_200;
        for now in [NOW, NOW + 1, end - 1] {
            assert!(counts(&made, &keys, HOST, 2, now), "{now}");
        }
        for now in [end, end + 1, i64::MAX, NOW - 1, 0, i64::MIN] {
            assert!(!counts(&made, &keys, HOST, 2, now), "{now}");
        }
    }

    #[test]
    fn a_pass_is_for_one_site_and_one_password() {
        let made = issue(&key(1), HOST, &version(2), NOW);
        let keys = [key(1)];
        assert!(!counts(&made, &keys, "other.example.org", 2, NOW));
        assert!(!counts(&made, &keys, "", 2, NOW));
        assert!(!counts(&made, &keys, HOST, 3, NOW));
    }

    #[test]
    fn every_key_that_is_still_there_counts() {
        let made = issue(&key(1), HOST, &version(2), NOW);
        assert!(counts(&made, &[key(5), key(1)], HOST, 2, NOW));
        assert!(!counts(&made, &[key(5)], HOST, 2, NOW));
        assert!(!counts(&made, &[], HOST, 2, NOW));
    }

    #[test]
    fn a_longer_end_is_not_believed() {
        let end = (NOW + 43_201).to_be_bytes();
        let made = pass(&key(1), HOST, &version(2), end);
        assert!(!counts(&made, &[key(1)], HOST, 2, NOW));
        assert!(counts(&made, &[key(1)], HOST, 2, NOW + 1));
    }

    #[test]
    fn what_is_no_token_is_no_pass() {
        let made = issue(&key(1), HOST, &version(2), NOW).to_hex();
        for text in [
            "",
            "x",
            &made.to_uppercase(),
            made.trim_start_matches('0'),
            &format!("{made}0"),
        ] {
            assert!(!is_valid(
                &[key(1)],
                text.as_bytes(),
                HOST,
                &version(2),
                NOW
            ));
        }
    }

    #[test]
    fn the_key_is_not_shown() {
        assert_eq!(format!("{:?}", key(3)), "PassKey(<redacted>)");
        assert_eq!(key(3).as_bytes(), &[3; 32]);
    }

    #[test]
    fn the_cookie_is_host_only() {
        let set = PASS_COOKIE.set(
            &issue(&key(1), HOST, &version(2), NOW),
            Some(PASS_SECONDS.into()),
        );
        assert!(set.as_str().starts_with("__Host-stuffcloud-site="));
        assert!(
            set.as_str()
                .ends_with("; Path=/; Secure; HttpOnly; SameSite=Lax; Max-Age=43200")
        );
    }
}
