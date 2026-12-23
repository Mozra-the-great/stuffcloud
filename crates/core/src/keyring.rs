//! The keys of the write-only secrets and the encryption under them (ADR 0010 addendum
//! "write-only secrets", #152).
//!
//! The operator supplies the keys as text (`STUFFCLOUD_SECRETS_KEY_FILE`): one or more lines
//! `<key id>:<32 random bytes, base64>`. The first line is the **active** key, which encrypts; the
//! others only decrypt, so a key can be replaced without entering a secret again.
//!
//! The cipher is XChaCha20-Poly1305 (the crate `chacha20poly1305`). What is authenticated with
//! a ciphertext but not part of it ([`associated_data`]) names its place: the kind and key of the
//! resource, the field, the values the secret is bound to ([`crate::secret::bound_values`]: the
//! server a password is for) and the key id, each with its length in front. So no two places have the
//! same bytes: a ciphertext moved to another field, group or key id does not decrypt, and neither does
//! one whose server was changed in the database without the key (#366).
//!
//! What is encrypted is the text padded to whole blocks of [`PADDED_BLOCK`] bytes, so the stored
//! length says no more than in which block a secret ends.
//!
//! This crate has no source of randomness: the caller of [`Keyring::seal_with_nonce`] supplies the
//! nonce, 24 fresh bytes of the operating system's random source for every call.
//! `scripts/ci/check_crypto.py` lists the one place in the product that calls it.
//!
//! A ciphertext that shares its column with plain text (the TOTP secrets of accounts, #350) is
//! stored as one text that names the scheme ([`Sealed::to_text`]).
//!
//! No message and no `Debug` output holds a key, a secret or a piece of the text that was parsed.

use std::fmt;

use base64ct::{Base64, Encoding};
use chacha20poly1305::aead::{Aead, Payload};
use chacha20poly1305::{KeyInit, XChaCha20Poly1305};
use serde::Serialize;
use zeroize::Zeroizing;

use crate::secret::Secret;

/// Length of a key in bytes.
pub const KEY_BYTES: usize = 32;

/// Length of a key in base64, padding included.
pub const KEY_BASE64_LEN: usize = 44;

/// Length of a nonce in bytes: 192 bits, so random ones never repeat.
pub const NONCE_BYTES: usize = 24;

/// Longest key id.
pub const MAX_KEY_ID_LEN: usize = 32;

/// Most keys a key file holds.
pub const MAX_KEYS: usize = 32;

/// The plain text is padded to a multiple of this many bytes: every secret of up to 255 bytes has a
/// ciphertext of the same length.
pub const PADDED_BLOCK: usize = 256;

/// The byte between a text and the zeros that fill its last block.
const PADDING_MARK: u8 = 0x80;

/// First part of the associated data: the format of what is stored. `v1` (never released) had neither
/// the bound values nor the padding; such a ciphertext does not decrypt.
const FORMAT: &str = "stuffcloud-secret-v2";

/// What a sealed secret starts with as one text: the name of the scheme. No base32 text starts
/// with it.
pub const SEALED_PREFIX: &str = "sealed1:";

/// Whether a text is a key id: 1 to [`MAX_KEY_ID_LEN`] of `a-z`, `0-9` and `-`.
#[must_use]
pub fn is_key_id(text: &str) -> bool {
    (1..=MAX_KEY_ID_LEN).contains(&text.len())
        && text
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
}

/// What is wrong with a line of a key file. The text never repeats the line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum LineProblem {
    /// There is no `:` in it.
    NoSeparator,
    /// The part before the `:` is not a key id ([`is_key_id`]).
    Id,
    /// The part after the `:` is not 32 bytes in base64.
    Key,
    /// The key is all zeros: a placeholder, not 32 random bytes.
    Placeholder,
    /// An earlier line has the same key id.
    DuplicateId,
    /// An earlier line has the same key under another id: replacing one with the other would
    /// change nothing.
    DuplicateKey,
}

/// Why a text is not a key file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum KeyFileError {
    /// There is no key in it.
    Empty,
    /// It has more than [`MAX_KEYS`] keys.
    TooMany,
    /// A line is wrong.
    Line {
        /// The line, counted from 1.
        number: usize,
        /// What is wrong with it.
        problem: LineProblem,
    },
}

impl fmt::Display for LineProblem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoSeparator => f.write_str("expected <key id>:<base64 of 32 random bytes>"),
            Self::Id => write!(
                f,
                "the key id must have 1 to {MAX_KEY_ID_LEN} of the characters a-z, 0-9 and '-'"
            ),
            Self::Key => write!(
                f,
                "the key must be {KEY_BYTES} bytes in base64 ({KEY_BASE64_LEN} characters with the padding)"
            ),
            Self::Placeholder => f.write_str("the key is a placeholder, not random bytes"),
            Self::DuplicateId => f.write_str("an earlier line has the same key id"),
            Self::DuplicateKey => f.write_str("an earlier line has the same key"),
        }
    }
}

impl fmt::Display for KeyFileError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => f.write_str("there is no key in it"),
            Self::TooMany => write!(f, "it has more than {MAX_KEYS} keys"),
            Self::Line { number, problem } => write!(f, "line {number}: {problem}"),
        }
    }
}

impl std::error::Error for KeyFileError {}

/// One key. The bytes are overwritten when it is dropped.
struct Key {
    id: String,
    bytes: Zeroizing<[u8; KEY_BYTES]>,
}

impl Key {
    fn cipher(&self) -> XChaCha20Poly1305 {
        XChaCha20Poly1305::new((&*self.bytes).into())
    }
}

/// The place of a secret: the resource and the field it belongs to, and what it is bound to there.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Place<'a> {
    /// The kind of the resource (`settings`).
    pub kind: &'a str,
    /// The key of the resource (`smtp`).
    pub key: &'a str,
    /// The field of the resource (`password`).
    pub field: &'a str,
    /// The values the secret is bound to, as [`crate::secret::bound_values`] writes them; empty for a
    /// secret that belongs to no resource.
    pub bound: &'a str,
}

/// An encrypted secret, as it is stored.
#[derive(Clone, PartialEq, Eq)]
pub struct Sealed {
    /// The id of the key it is encrypted under.
    pub key_id: String,
    /// The nonce.
    pub nonce: [u8; NONCE_BYTES],
    /// The ciphertext with its authentication tag.
    pub ciphertext: Vec<u8>,
}

impl fmt::Debug for Sealed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Sealed")
            .field("key_id", &self.key_id)
            .finish_non_exhaustive()
    }
}

impl Sealed {
    /// The ciphertext as one text: `sealed1:<key id>:<nonce>:<ciphertext>`, both in base64.
    #[must_use]
    pub fn to_text(&self) -> String {
        format!(
            "{SEALED_PREFIX}{}:{}:{}",
            self.key_id,
            Base64::encode_string(&self.nonce),
            Base64::encode_string(&self.ciphertext)
        )
    }

    /// Reads [`Sealed::to_text`]; `None` for any other text.
    #[must_use]
    pub fn from_text(text: &str) -> Option<Self> {
        let mut parts = text.strip_prefix(SEALED_PREFIX)?.split(':');
        let (Some(key_id), Some(nonce), Some(ciphertext), None) =
            (parts.next(), parts.next(), parts.next(), parts.next())
        else {
            return None;
        };
        if !is_key_id(key_id) {
            return None;
        }
        Some(Self {
            key_id: key_id.to_owned(),
            nonce: Base64::decode_vec(nonce).ok()?.try_into().ok()?,
            ciphertext: Base64::decode_vec(ciphertext).ok()?,
        })
    }
}

/// Why a stored secret cannot be used, or none can be stored.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum Unavailable {
    /// The instance has no secrets key.
    KeyNotConfigured,
    /// The secrets key of the instance cannot be read or is not valid; the log says why.
    KeyInvalid,
    /// The key this secret was encrypted under is not in the key file.
    KeyMissing,
    /// The secret does not decrypt: the key with its id is another one, the stored bytes or what the
    /// secret is bound to (the server of a password) were changed in the database, or it was stored in
    /// an older format.
    CannotDecrypt,
}

impl fmt::Display for Unavailable {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::KeyNotConfigured => "the instance has no secrets key",
            Self::KeyInvalid => "the secrets key of the instance is not valid",
            Self::KeyMissing => "the key it was encrypted under is not in the key file",
            Self::CannotDecrypt => {
                "it does not decrypt (another key with the same id, stored bytes or a server changed in the database, or an older format)"
            }
        })
    }
}

/// Why a value could not be encrypted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SealFailure {
    /// There is no usable key.
    Unavailable(Unavailable),
    /// The random source or the cipher failed.
    Failed(String),
}

/// The keys of the instance as the code that stores secrets uses them: it encrypts under the active
/// key with a fresh nonce and opens under any. `app` implements it, because the keys and the nonces
/// come from outside `core` and `db`.
pub trait SecretCipher: fmt::Debug + Send + Sync {
    /// Encrypts a secret for its place under the active key.
    ///
    /// # Errors
    ///
    /// [`SealFailure`]; then there is no ciphertext.
    fn seal(&self, place: &Place<'_>, secret: &Secret) -> Result<Sealed, SealFailure>;

    /// Opens the secret of a place.
    ///
    /// # Errors
    ///
    /// Why it is unavailable.
    fn open(&self, place: &Place<'_>, sealed: &Sealed) -> Result<Secret, Unavailable>;
}

/// The secret could not be encrypted (longer than the cipher takes, which no storable one is).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SealError;

impl fmt::Display for SealError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("the secret could not be encrypted")
    }
}

impl std::error::Error for SealError {}

/// Why a stored secret does not open.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OpenError {
    /// The key it was encrypted under is not in the key file.
    UnknownKey,
    /// The key is not the one it was encrypted under (although it has the id), the stored bytes were
    /// changed or moved from another place, the values it is bound to are others, or the format is an
    /// older one.
    Refused,
}

impl fmt::Display for OpenError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::UnknownKey => "the key it was encrypted under is not in the key file",
            Self::Refused => {
                "it does not decrypt: the key with this id is another one, or what is stored was changed or has an older format"
            }
        })
    }
}

impl std::error::Error for OpenError {}

/// What is authenticated with the ciphertext of the secret at `place` under the key `key_id`: the
/// format and every part of the place, each with its length (8 bytes, little endian) in front.
#[must_use]
pub fn associated_data(place: &Place<'_>, key_id: &str) -> Vec<u8> {
    let mut data = Vec::new();
    for part in [
        FORMAT,
        place.kind,
        place.key,
        place.field,
        place.bound,
        key_id,
    ] {
        data.extend_from_slice(&u64::try_from(part.len()).unwrap_or(u64::MAX).to_le_bytes());
        data.extend_from_slice(part.as_bytes());
    }
    data
}

/// The text with the mark behind it and zeros up to the next multiple of [`PADDED_BLOCK`]. The buffer
/// never grows, so no copy of the text stays behind in memory.
fn padded(text: &str) -> Zeroizing<Vec<u8>> {
    let length = text
        .len()
        .saturating_add(1)
        .checked_next_multiple_of(PADDED_BLOCK)
        .unwrap_or(usize::MAX);
    let mut bytes = Zeroizing::new(Vec::with_capacity(length));
    bytes.extend_from_slice(text.as_bytes());
    bytes.push(PADDING_MARK);
    bytes.resize(length, 0);
    bytes
}

/// The text in [`padded`] bytes; `None` when they are none.
fn unpadded(bytes: &[u8]) -> Option<&str> {
    let mark = bytes.iter().rposition(|byte| *byte != 0)?;
    let (text, padding) = bytes.split_at_checked(mark)?;
    if padding.first() != Some(&PADDING_MARK) {
        return None;
    }
    std::str::from_utf8(text).ok()
}

/// The keys of a key file, the active one first.
pub struct Keyring {
    active: Key,
    older: Vec<Key>,
}

impl fmt::Debug for Keyring {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Keyring")
            .field(&self.ids().collect::<Vec<_>>())
            .finish()
    }
}

/// Reads the line `<key id>:<base64>`.
fn parse_line(line: &str) -> Result<Key, LineProblem> {
    let (id, encoded) = line.split_once(':').ok_or(LineProblem::NoSeparator)?;
    if !is_key_id(id) {
        return Err(LineProblem::Id);
    }
    let mut bytes = Zeroizing::new([0_u8; KEY_BYTES]);
    // The decoder takes a shorter text too; only a whole key fills the 32 bytes.
    let decoded = Base64::decode(encoded, &mut *bytes).map_err(|_invalid| LineProblem::Key)?;
    if decoded.len() != KEY_BYTES {
        return Err(LineProblem::Key);
    }
    if bytes.iter().all(|byte| *byte == 0) {
        return Err(LineProblem::Placeholder);
    }
    Ok(Key {
        id: id.to_owned(),
        bytes,
    })
}

/// The line of a key file for a key: what `secrets generate-key` prints. `None` when `id` is not a
/// key id. The bytes are 32 fresh ones of the operating system's random source.
#[must_use]
pub fn key_line(id: &str, bytes: &[u8; KEY_BYTES]) -> Option<Zeroizing<String>> {
    is_key_id(id).then(|| {
        let encoded = Zeroizing::new(Base64::encode_string(bytes));
        Zeroizing::new(format!("{id}:{}", *encoded))
    })
}

impl Keyring {
    /// Reads a key file. Empty lines are skipped; anything else is one key per line.
    ///
    /// # Errors
    ///
    /// The first problem, without a piece of the text.
    pub fn parse(text: &str) -> Result<Self, KeyFileError> {
        let mut keys: Vec<Key> = Vec::new();
        for (number, line) in (1_usize..).zip(text.lines()) {
            if line.is_empty() {
                continue;
            }
            let wrong = |problem| KeyFileError::Line { number, problem };
            let key = parse_line(line).map_err(wrong)?;
            if keys.iter().any(|known| known.id == key.id) {
                return Err(wrong(LineProblem::DuplicateId));
            }
            if keys.iter().any(|known| known.bytes == key.bytes) {
                return Err(wrong(LineProblem::DuplicateKey));
            }
            if keys.len() == MAX_KEYS {
                return Err(KeyFileError::TooMany);
            }
            keys.push(key);
        }
        let mut keys = keys.into_iter();
        Ok(Self {
            active: keys.next().ok_or(KeyFileError::Empty)?,
            older: keys.collect(),
        })
    }

    /// The id of the active key.
    #[must_use]
    pub fn active_id(&self) -> &str {
        &self.active.id
    }

    fn keys(&self) -> impl Iterator<Item = &Key> {
        std::iter::once(&self.active).chain(&self.older)
    }

    /// The ids of every key, the active one first.
    pub fn ids(&self) -> impl Iterator<Item = &str> {
        self.keys().map(|key| key.id.as_str())
    }

    /// Encrypts a secret for its place under the active key. `nonce` must be fresh random bytes
    /// for every call (see the module documentation).
    ///
    /// # Errors
    ///
    /// [`SealError`] for a secret longer than the cipher takes.
    pub fn seal_with_nonce(
        &self,
        nonce: [u8; NONCE_BYTES],
        place: &Place<'_>,
        secret: &Secret,
    ) -> Result<Sealed, SealError> {
        let ciphertext = self
            .active
            .cipher()
            .encrypt(
                (&nonce).into(),
                Payload {
                    msg: &padded(secret.expose()),
                    aad: &associated_data(place, &self.active.id),
                },
            )
            .map_err(|_too_long| SealError)?;
        Ok(Sealed {
            key_id: self.active.id.clone(),
            nonce,
            ciphertext,
        })
    }

    /// Decrypts the secret of a place.
    ///
    /// # Errors
    ///
    /// [`OpenError`] when the key is unknown or anything about the ciphertext or its place is not
    /// what was encrypted.
    pub fn open(&self, place: &Place<'_>, sealed: &Sealed) -> Result<Secret, OpenError> {
        let key = self
            .keys()
            .find(|key| key.id == sealed.key_id)
            .ok_or(OpenError::UnknownKey)?;
        let bytes = Zeroizing::new(
            key.cipher()
                .decrypt(
                    (&sealed.nonce).into(),
                    Payload {
                        msg: &sealed.ciphertext,
                        aad: &associated_data(place, &key.id),
                    },
                )
                .map_err(|_refused| OpenError::Refused)?,
        );
        unpadded(&bytes)
            .map(|text| Secret::new(text.to_owned()))
            .ok_or(OpenError::Refused)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SMTP: Place<'static> = Place {
        kind: "settings",
        key: "smtp",
        field: "password",
        bound: SERVER,
    };

    /// What the password is bound to.
    const SERVER: &str = r#"[["host","smtp.example.com"],["port",587]]"#;

    /// The line of an obviously artificial key: one byte, 32 times.
    fn line(id: &str, byte: u8) -> String {
        key_line(id, &[byte; KEY_BYTES]).unwrap().to_string()
    }

    fn ring(lines: &[String]) -> Keyring {
        Keyring::parse(&lines.join("\n")).unwrap()
    }

    fn secret() -> Secret {
        Secret::new("hunter2".to_owned())
    }

    fn problem(text: &str) -> KeyFileError {
        Keyring::parse(text).unwrap_err()
    }

    fn at(number: usize, problem: LineProblem) -> KeyFileError {
        KeyFileError::Line { number, problem }
    }

    #[test]
    fn key_ids() {
        for good in ["a", "k1", "2026-12", "-", &"a".repeat(MAX_KEY_ID_LEN)] {
            assert!(is_key_id(good), "{good}");
        }
        for bad in [
            "",
            "A",
            "a_b",
            "a b",
            "a:b",
            "\u{e4}",
            &"a".repeat(MAX_KEY_ID_LEN + 1),
        ] {
            assert!(!is_key_id(bad), "{bad}");
        }
    }

    #[test]
    fn the_first_line_is_the_active_key() {
        let keys = ring(&[line("new", 1), line("old", 2)]);
        assert_eq!(keys.active_id(), "new");
        assert_eq!(keys.ids().collect::<Vec<_>>(), ["new", "old"]);
        assert_eq!(format!("{keys:?}"), r#"Keyring(["new", "old"])"#);
    }

    #[test]
    fn line_ends_and_empty_lines_do_not_matter() {
        let text = format!("\n{}\r\n\r\n{}\n\n", line("a", 1), line("b", 2));
        assert_eq!(
            Keyring::parse(&text).unwrap().ids().collect::<Vec<_>>(),
            ["a", "b"]
        );
    }

    #[test]
    fn a_line_has_44_characters_of_base64() {
        let text = line("k1", 7);
        let (id, encoded) = text.split_once(':').unwrap();
        assert_eq!((id, encoded.len()), ("k1", KEY_BASE64_LEN));
        assert!(encoded.ends_with('='));
        assert!(key_line("K1", &[7; KEY_BYTES]).is_none());
    }

    #[test]
    fn every_problem_names_its_line() {
        let good = line("a", 1);
        assert_eq!(problem(""), KeyFileError::Empty);
        assert_eq!(problem("\n\r\n"), KeyFileError::Empty);
        assert_eq!(problem("a"), at(1, LineProblem::NoSeparator));
        assert_eq!(
            problem(&format!("{good}\n\nb")),
            at(3, LineProblem::NoSeparator)
        );
        assert_eq!(
            problem(good.strip_prefix('a').unwrap()),
            at(1, LineProblem::Id)
        );
        assert_eq!(problem(&good.replacen('a', "A", 1)), at(1, LineProblem::Id));
        let encode = |bytes: &[u8]| format!("k:{}", Base64::encode_string(bytes));
        for (text, what) in [
            ("k:".to_owned(), "no key"),
            (encode(&[1; 31]), "31 bytes"),
            (encode(&[1; 33]), "33 bytes"),
            (encode(&[1; 64]), "64 bytes"),
            (format!("{good} "), "a space at the end"),
            (good.trim_end_matches('=').to_owned(), "no padding"),
            (good.replacen("AQEB", "AQ-B", 1), "the URL alphabet"),
            (good.replace("AQE=", "AQF="), "bits after the last byte"),
        ] {
            assert_eq!(problem(&text), at(1, LineProblem::Key), "{what}");
        }
        assert_eq!(
            problem(&encode(&[0; KEY_BYTES])),
            at(1, LineProblem::Placeholder)
        );
        assert_eq!(
            problem(&format!("{good}\n{}", line("a", 2))),
            at(2, LineProblem::DuplicateId)
        );
        assert_eq!(
            problem(&format!("{good}\n{}", line("b", 1))),
            at(2, LineProblem::DuplicateKey)
        );
    }

    #[test]
    fn a_key_with_one_bit_set_is_no_placeholder() {
        let mut bytes = [0_u8; KEY_BYTES];
        bytes[31] = 1;
        assert!(Keyring::parse(&key_line("k", &bytes).unwrap()).is_ok());
    }

    #[test]
    fn a_file_has_at_most_32_keys() {
        let lines: Vec<String> = (1_u8..=33)
            .map(|byte| line(&format!("k{byte}"), byte))
            .collect();
        assert_eq!(ring(&lines[..MAX_KEYS]).ids().count(), MAX_KEYS);
        assert_eq!(problem(&lines.join("\n")), KeyFileError::TooMany);
    }

    #[test]
    fn messages_are_fixed_sentences() {
        let text = |problem| at(4, problem).to_string();
        assert_eq!(
            text(LineProblem::NoSeparator),
            "line 4: expected <key id>:<base64 of 32 random bytes>"
        );
        assert_eq!(
            text(LineProblem::Id),
            "line 4: the key id must have 1 to 32 of the characters a-z, 0-9 and '-'"
        );
        assert_eq!(
            text(LineProblem::Key),
            "line 4: the key must be 32 bytes in base64 (44 characters with the padding)"
        );
        assert_eq!(
            text(LineProblem::Placeholder),
            "line 4: the key is a placeholder, not random bytes"
        );
        assert_eq!(
            text(LineProblem::DuplicateId),
            "line 4: an earlier line has the same key id"
        );
        assert_eq!(
            text(LineProblem::DuplicateKey),
            "line 4: an earlier line has the same key"
        );
        assert_eq!(KeyFileError::Empty.to_string(), "there is no key in it");
        assert_eq!(
            KeyFileError::TooMany.to_string(),
            "it has more than 32 keys"
        );
        assert_eq!(SealError.to_string(), "the secret could not be encrypted");
        assert_eq!(
            OpenError::UnknownKey.to_string(),
            "the key it was encrypted under is not in the key file"
        );
        assert_eq!(
            OpenError::Refused.to_string(),
            "it does not decrypt: the key with this id is another one, or what is stored was changed or has an older format"
        );
    }

    #[test]
    fn a_secret_opens_at_its_place_only() {
        let keys = ring(&[line("k1", 1)]);
        let sealed = keys
            .seal_with_nonce([9; NONCE_BYTES], &SMTP, &secret())
            .unwrap();
        assert_eq!(sealed.key_id, "k1");
        assert_eq!(sealed.nonce, [9; NONCE_BYTES]);
        assert_eq!(sealed.ciphertext.len(), PADDED_BLOCK + 16);
        assert_eq!(format!("{sealed:?}"), r#"Sealed { key_id: "k1", .. }"#);
        assert_eq!(keys.open(&SMTP, &sealed), Ok(secret()));
        for moved in [
            Place {
                kind: "zone",
                ..SMTP
            },
            Place {
                key: "oidc",
                ..SMTP
            },
            Place {
                field: "secret",
                ..SMTP
            },
            // The same letters, cut in another place.
            Place {
                key: "smtpp",
                field: "assword",
                ..SMTP
            },
            // Another server, and none.
            Place {
                bound: r#"[["host","smtp.example.net"],["port",587]]"#,
                ..SMTP
            },
            Place { bound: "", ..SMTP },
        ] {
            assert_eq!(keys.open(&moved, &sealed), Err(OpenError::Refused));
        }
    }

    #[test]
    fn a_changed_ciphertext_nonce_or_key_id_does_not_open() {
        let keys = ring(&[line("k1", 1), line("k2", 2)]);
        let sealed = keys
            .seal_with_nonce([9; NONCE_BYTES], &SMTP, &secret())
            .unwrap();
        for index in 0..sealed.ciphertext.len() {
            let mut changed = sealed.clone();
            changed.ciphertext[index] ^= 1;
            assert_eq!(keys.open(&SMTP, &changed), Err(OpenError::Refused));
        }
        let mut changed = sealed.clone();
        changed.nonce[0] ^= 1;
        assert_eq!(keys.open(&SMTP, &changed), Err(OpenError::Refused));
        let mut changed = sealed.clone();
        changed.ciphertext.clear();
        assert_eq!(keys.open(&SMTP, &changed), Err(OpenError::Refused));
        let mut changed = sealed.clone();
        changed.key_id = "k2".to_owned();
        assert_eq!(keys.open(&SMTP, &changed), Err(OpenError::Refused));
        changed.key_id = "k3".to_owned();
        assert_eq!(keys.open(&SMTP, &changed), Err(OpenError::UnknownKey));
        // The same key under another id: the id is part of what is authenticated.
        let renamed = ring(&[line("k9", 1)]);
        changed.key_id = "k9".to_owned();
        assert_eq!(renamed.open(&SMTP, &changed), Err(OpenError::Refused));
        // Another key under the same id: the wrong key file.
        let wrong = ring(&[line("k1", 3)]);
        assert_eq!(wrong.open(&SMTP, &sealed), Err(OpenError::Refused));
    }

    #[test]
    fn an_older_key_opens_and_the_active_one_seals() {
        let before = ring(&[line("old", 1)]);
        let sealed = before
            .seal_with_nonce([9; NONCE_BYTES], &SMTP, &secret())
            .unwrap();
        let after = ring(&[line("new", 2), line("old", 1)]);
        assert_eq!(after.open(&SMTP, &sealed), Ok(secret()));
        let again = after
            .seal_with_nonce([8; NONCE_BYTES], &SMTP, &secret())
            .unwrap();
        assert_eq!(again.key_id, "new");
        assert_eq!(before.open(&SMTP, &again), Err(OpenError::UnknownKey));
    }

    #[test]
    fn a_plaintext_that_is_no_padded_text_is_refused() {
        let keys = ring(&[line("k1", 1)]);
        let encrypted = |msg: &[u8]| raw(&keys, msg, &associated_data(&SMTP, "k1"));
        for wrong in [
            &b""[..],
            b"\0\0",
            b"hunter2",
            b"hunter2\0",
            b"hunter2\x01\0",
            b"\xff\xfe\x80\0",
        ] {
            assert_eq!(
                keys.open(&SMTP, &encrypted(wrong)),
                Err(OpenError::Refused),
                "{wrong:?}"
            );
        }
        assert_eq!(keys.open(&SMTP, &encrypted(b"hunter2\x80\0")), Ok(secret()));
    }

    /// These bytes encrypted with this associated data under the active key.
    fn raw(keys: &Keyring, msg: &[u8], aad: &[u8]) -> Sealed {
        let nonce = [9_u8; NONCE_BYTES];
        Sealed {
            key_id: keys.active_id().to_owned(),
            nonce,
            ciphertext: keys
                .active
                .cipher()
                .encrypt((&nonce).into(), Payload { msg, aad })
                .unwrap(),
        }
    }

    #[test]
    fn the_length_says_only_in_which_block_a_secret_ends() {
        for (length, padded_length) in [
            (0, 256),
            (1, 256),
            (255, 256),
            (256, 512),
            (511, 512),
            (512, 768),
            (1024, 1280),
        ] {
            let text = "x".repeat(length);
            let bytes = padded(&text);
            assert_eq!(bytes.len(), padded_length, "{length}");
            assert_eq!(unpadded(&bytes), Some(text.as_str()), "{length}");
        }
        // A text can end in what looks like padding.
        let text = "\u{80}\0\0";
        assert_eq!(unpadded(&padded(text)), Some(text));
    }

    /// The format before #366 (without the bound values and the padding) was never released: the
    /// secrets of a development database with it have to be entered again.
    #[test]
    fn the_older_format_is_refused() {
        let keys = ring(&[line("k1", 1)]);
        let mut aad = Vec::new();
        for part in ["stuffcloud-secret-v1", "settings", "smtp", "password", "k1"] {
            aad.extend_from_slice(&u64::try_from(part.len()).unwrap().to_le_bytes());
            aad.extend_from_slice(part.as_bytes());
        }
        let old = raw(&keys, b"hunter2", &aad);
        assert_eq!(keys.open(&SMTP, &old), Err(OpenError::Refused));
    }

    #[test]
    fn the_associated_data_is_the_documented_format() {
        let place = Place {
            kind: "k",
            key: "",
            field: "f\u{e4}",
            bound: "[]",
        };
        let mut expected = Vec::new();
        for (length, part) in [
            (20_u8, "stuffcloud-secret-v2"),
            (1, "k"),
            (0, ""),
            (3, "f\u{e4}"),
            (2, "[]"),
            (2, "k1"),
        ] {
            expected.extend_from_slice(&[length, 0, 0, 0, 0, 0, 0, 0]);
            expected.extend_from_slice(part.as_bytes());
        }
        assert_eq!(associated_data(&place, "k1"), expected);
    }

    #[test]
    fn a_sealed_secret_is_one_text_and_back() {
        let sealed = Sealed {
            key_id: "k-1".to_owned(),
            nonce: [0; NONCE_BYTES],
            ciphertext: vec![255; 17],
        };
        let nonce = "A".repeat(32);
        let ciphertext = "////";
        let text = sealed.to_text();
        assert!(text.starts_with(&format!("sealed1:k-1:{nonce}:////")));
        assert_eq!(Sealed::from_text(&text), Some(sealed));
        let short = Base64::encode_string(&[0; NONCE_BYTES - 1]);
        let long = Base64::encode_string(&[0; NONCE_BYTES + 1]);
        for wrong in [
            String::new(),
            "JBSWY3DPEHPK3PXPJBSWY3DPEHPK3PXP".to_owned(),
            text.replace("sealed1:", "sealed2:"),
            text.replace("sealed1:", ""),
            format!("sealed1:k-1:{nonce}"),
            format!("{text}:"),
            format!("sealed1:K:{nonce}:{ciphertext}"),
            format!("sealed1::{nonce}:{ciphertext}"),
            format!("sealed1:k:{short}:////"),
            format!("sealed1:k:{long}:////"),
            format!("sealed1:k:{nonce}:///"),
            format!("sealed1:k:*{nonce}:////"),
        ] {
            assert_eq!(Sealed::from_text(&wrong), None);
        }
    }

    #[test]
    fn the_reasons_are_sentences_and_stable_names() {
        for (reason, name, text) in [
            (
                Unavailable::KeyNotConfigured,
                "\"key_not_configured\"",
                "the instance has no secrets key",
            ),
            (
                Unavailable::KeyInvalid,
                "\"key_invalid\"",
                "the secrets key of the instance is not valid",
            ),
            (
                Unavailable::KeyMissing,
                "\"key_missing\"",
                "the key it was encrypted under is not in the key file",
            ),
            (
                Unavailable::CannotDecrypt,
                "\"cannot_decrypt\"",
                "it does not decrypt (another key with the same id, stored bytes or a server changed in the database, or an older format)",
            ),
        ] {
            assert_eq!(serde_json::to_string(&reason).unwrap(), name);
            assert_eq!(reason.to_string(), text);
        }
    }
}
