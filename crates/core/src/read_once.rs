//! A text that can be read once (H-09, #53, ADR 0074): what `app`, `edge` and Caddy say to each other about it.
//!
//! - **Every version of such a text has a random id.** All its files lie in a directory with that name, so nobody finds them by their path. When
//!   `edge` lets somebody read the text it makes an empty file with the same name, the mark, and names the id to Caddy ([`TEXT_HEADER`]).
//! - **Only a form that somebody sends reads a text** ([`is_confirmed`]). A `GET` or a `HEAD` never does, so a program that looks at a link for a
//!   preview leaves the text there.

use std::fmt;

use serde::{Deserialize, Serialize};

/// Bytes in a [`ReadId`].
pub const READ_ID_BYTES: usize = 16;

/// The path that takes the answer to "read it now?".
pub const VIEW_PATH: &str = "/.stuffcloud/view";

/// The path under which Caddy asks `edge` for the page of such a text. No visitor gets to it: nothing below `/.stuffcloud/` is passed on by this name.
pub const FRONT_PATH: &str = "/.stuffcloud/text";

/// The header in which `edge` names the version that Caddy sends. Caddy takes it off everything that a visitor sends or gets.
pub const TEXT_HEADER: &str = "X-Stuffcloud-Text";

/// The name and the value of the only field of the form.
pub const CONFIRM_FIELD: (&str, &str) = ("read", "once");

/// Which version of a text it is that can be read once: random, and new with every version that its owner sends.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct ReadId(u128);

/// Something is no [`ReadId`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NoReadId;

impl fmt::Display for NoReadId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("not the id of a text that can be read once")
    }
}

impl std::error::Error for NoReadId {}

impl ReadId {
    /// The id of these bytes, which the caller has drawn.
    #[must_use]
    pub const fn from_bytes(bytes: [u8; READ_ID_BYTES]) -> Self {
        Self(u128::from_be_bytes(bytes))
    }

    /// The bytes.
    #[must_use]
    pub const fn to_bytes(self) -> [u8; READ_ID_BYTES] {
        self.0.to_be_bytes()
    }

    /// The name of its directory and of its mark: 32 hexadecimal digits.
    #[must_use]
    pub fn name(self) -> String {
        format!("{:032x}", self.0)
    }

    /// The id with this name, in the one form that [`ReadId::name`] writes.
    ///
    /// # Errors
    ///
    /// [`NoReadId`] for every other text.
    pub fn parse(name: &str) -> Result<Self, NoReadId> {
        let id = u128::from_str_radix(name, 16).map_or(Self(0), Self);
        // Upper case, a sign or fewer digits mean the same number, and are not what we write.
        if id.name() == name {
            Ok(id)
        } else {
            Err(NoReadId)
        }
    }
}

/// Leaves the id out: whoever has it knows where the text is.
impl fmt::Debug for ReadId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ReadId")
    }
}

impl From<ReadId> for String {
    fn from(id: ReadId) -> Self {
        id.name()
    }
}

impl TryFrom<String> for ReadId {
    type Error = NoReadId;

    fn try_from(name: String) -> Result<Self, NoReadId> {
        Self::parse(&name)
    }
}

/// Whether this is the body of the form on the page that asks.
#[must_use]
pub fn is_confirmed(body: &[u8]) -> bool {
    let (name, value) = CONFIRM_FIELD;
    std::str::from_utf8(body)
        .ok()
        .and_then(|body| body.split_once('='))
        == Some((name, value))
}

#[cfg(test)]
mod tests {
    use super::*;

    const NAME: &str = "00ff102030405060708090a0b0c0d0e0";

    #[test]
    fn an_id_has_one_name() {
        let id = ReadId::parse(NAME).unwrap();
        assert_eq!(id.name(), NAME);
        assert_eq!(ReadId::from_bytes(id.to_bytes()), id);
        assert_eq!(id.to_bytes()[..3], [0x00, 0xff, 0x10]);
        assert_eq!(format!("{id:?}"), "ReadId");
        for wrong in [
            "",
            "00",
            "00FF102030405060708090A0B0C0D0E0",
            "00ff102030405060708090a0b0c0d0e",
            "00ff102030405060708090a0b0c0d0e00",
            "00ff102030405060708090a0b0c0d0eg",
            "+0ff102030405060708090a0b0c0d0e0",
            "../f102030405060708090a0b0c0d0e0",
            " 0ff102030405060708090a0b0c0d0e0",
        ] {
            assert_eq!(ReadId::parse(wrong), Err(NoReadId), "{wrong:?}");
        }
        assert_eq!(
            NoReadId.to_string(),
            "not the id of a text that can be read once"
        );
    }

    #[test]
    fn an_id_is_stored_by_its_name() {
        let id = ReadId::parse(NAME).unwrap();
        let json = serde_json::to_string(&id).unwrap();
        assert_eq!(json, format!("\"{NAME}\""));
        assert_eq!(serde_json::from_str::<ReadId>(&json).unwrap(), id);
        assert!(serde_json::from_str::<ReadId>("\"..\"").is_err());
    }

    #[test]
    fn only_our_form_confirms() {
        assert!(is_confirmed(b"read=once"));
        for body in [
            &b""[..],
            b"read",
            b"read=",
            b"read=twice",
            b"read=once&",
            b"read=once&read=once",
            b"read=once=",
            b"Read=once",
            b"read=%6fnce",
            b" read=once",
            b"read=once\n",
            b"read=once\xff",
        ] {
            assert!(!is_confirmed(body), "{body:?}");
        }
    }
}
