//! A second, strict look at what an authenticator and a browser wrote, next to the parser of the
//! library. The library reads generously: it takes the last of two equal keys, ignores bytes after
//! the end, compares origins as parsed addresses and takes any `alg` beside a certificate. Here
//! such an answer is refused. Nothing is accepted here: an answer passes only when **both** readers
//! accept it, so a mistake in this file can refuse a good passkey but never let a bad one in.

use std::borrow::Cow;
use std::collections::BTreeMap;

use serde::Deserialize;
use serde::de::IgnoredAny;
use stuffcloud_core::passkey::MAX_CREDENTIAL_ID_BYTES;

use crate::Refusal;

/// Deepest nesting read. What WebAuthn defines has four levels.
const MAX_DEPTH: usize = 16;

/// Attested credential data follows (a flag of the authenticator data).
const ATTESTED: u8 = 0x40;
/// Extension data follows.
const EXTENDED: u8 = 0x80;

/// The COSE number of ECDSA with P-256.
const ES256: i128 = -7;

/// A CBOR item, as far as the checks look at it.
#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Item<'a> {
    Int(i128),
    Bytes(&'a [u8]),
    Text(&'a [u8]),
    Map(BTreeMap<Item<'a>, Item<'a>>),
    /// Arrays, tags, floats and simple values: read to find their end, not looked at.
    Other,
}

/// The items of `rest`, from the front. Every length is checked against what is left.
struct Reader<'a> {
    rest: &'a [u8],
}

impl<'a> Reader<'a> {
    fn take(&mut self, count: u64) -> Option<&'a [u8]> {
        let (taken, rest) = self.rest.split_at_checked(usize::try_from(count).ok()?)?;
        self.rest = rest;
        Some(taken)
    }

    /// The next `N` bytes.
    fn array<const N: usize>(&mut self) -> Option<[u8; N]> {
        let (taken, rest) = self.rest.split_first_chunk::<N>()?;
        self.rest = rest;
        Some(*taken)
    }

    /// The next item, nested at most `depth` deep. Strings, arrays and maps of indefinite length
    /// and maps with a repeated key are refused: no authenticator may write them (CTAP2 canonical
    /// CBOR), and two readers could understand them differently.
    fn item(&mut self, depth: usize) -> Option<Item<'a>> {
        let depth = depth.checked_sub(1)?;
        let [head] = self.array()?;
        let argument = match head & 0x1f {
            short @ 0..=23 => u64::from(short),
            24 => u8::from_be_bytes(self.array()?).into(),
            25 => u16::from_be_bytes(self.array()?).into(),
            26 => u32::from_be_bytes(self.array()?).into(),
            27 => u64::from_be_bytes(self.array()?),
            _ => return None,
        };
        Some(match head >> 5 {
            0 => Item::Int(i128::from(argument)),
            // -1 - argument
            1 => Item::Int(!i128::from(argument)),
            2 => Item::Bytes(self.take(argument)?),
            3 => Item::Text(self.take(argument)?),
            4 => {
                for _entry in 0..argument {
                    let _item = self.item(depth)?;
                }
                Item::Other
            }
            5 => {
                let mut map = BTreeMap::new();
                for _entry in 0..argument {
                    let (key, value) = (self.item(depth)?, self.item(depth)?);
                    if map.insert(key, value).is_some() {
                        return None;
                    }
                }
                Item::Map(map)
            }
            6 => {
                let _tagged = self.item(depth)?;
                Item::Other
            }
            _ => Item::Other,
        })
    }

    fn map(&mut self) -> Option<BTreeMap<Item<'a>, Item<'a>>> {
        match self.item(MAX_DEPTH)? {
            Item::Map(map) => Some(map),
            _ => None,
        }
    }
}

/// The map that is all of `bytes`.
fn whole_map(bytes: &[u8]) -> Option<BTreeMap<Item<'_>, Item<'_>>> {
    let mut reader = Reader { rest: bytes };
    let map = reader.map()?;
    reader.rest.is_empty().then_some(map)
}

/// The new passkey in the authenticator data of a registration.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Attested<'a> {
    /// The credential id.
    pub(crate) id: &'a [u8],
    /// The COSE key, exactly as the authenticator wrote it.
    pub(crate) key: &'a [u8],
}

/// Authenticator data that ends where its last member ends.
struct AuthenticatorData<'a> {
    attested: Option<Attested<'a>>,
}

fn read_authenticator_data(bytes: &[u8]) -> Option<AuthenticatorData<'_>> {
    // The hash of the relying party id, the flags and the counter.
    let (header, rest) = bytes.split_first_chunk::<37>()?;
    let [.., flags, _, _, _, _] = *header;
    let mut reader = Reader { rest };
    let attested = if flags & ATTESTED == 0 {
        None
    } else {
        let _aaguid = reader.take(16)?;
        let length = u16::from_be_bytes(reader.array()?);
        let id = reader.take(length.into())?;
        if !(1..=MAX_CREDENTIAL_ID_BYTES).contains(&id.len()) {
            return None;
        }
        let from_key = reader.rest;
        let _key = reader.map()?;
        let key = from_key.strip_suffix(reader.rest)?;
        Some(Attested { id, key })
    };
    if flags & EXTENDED != 0 {
        let _extensions = reader.map()?;
    }
    reader
        .rest
        .is_empty()
        .then_some(AuthenticatorData { attested })
}

/// Checks the form of the authenticator data of a signature.
///
/// # Errors
///
/// [`Refusal::Malformed`].
pub(crate) fn authenticator_data(bytes: &[u8]) -> Result<(), Refusal> {
    match read_authenticator_data(bytes) {
        Some(_data) => Ok(()),
        None => Err(Refusal::Malformed),
    }
}

/// Whether the attestation statement is of a format we take. We ask for none, so a browser sends
/// `none` or, from an authenticator without a model number, `packed` signed by the passkey itself.
/// A statement with a certificate is checked and not trusted for anything.
fn is_known_statement(format: &[u8], statement: &BTreeMap<Item<'_>, Item<'_>>) -> bool {
    match format {
        b"none" => statement.is_empty(),
        // The library compares `alg` with the passkey, but not with a certificate. That one has a
        // P-256 key (`has_accepted_certificate`).
        b"packed" => {
            !statement.contains_key(&Item::Text(b"x5c"))
                || statement.get(&Item::Text(b"alg")) == Some(&Item::Int(ES256))
        }
        b"fido-u2f" => true,
        _ => false,
    }
}

fn read_attestation_object(bytes: &[u8]) -> Option<Attested<'_>> {
    let mut object = whole_map(bytes)?;
    let Item::Text(format) = object.remove(&Item::Text(b"fmt"))? else {
        return None;
    };
    let Item::Map(statement) = object.remove(&Item::Text(b"attStmt"))? else {
        return None;
    };
    let Item::Bytes(data) = object.remove(&Item::Text(b"authData"))? else {
        return None;
    };
    if !is_known_statement(format, &statement) {
        return None;
    }
    read_authenticator_data(data)?.attested
}

/// Checks the form of an attestation object and finds the new passkey in it.
///
/// # Errors
///
/// [`Refusal::Malformed`].
pub(crate) fn attestation_object(bytes: &[u8]) -> Result<Attested<'_>, Refusal> {
    read_attestation_object(bytes).ok_or(Refusal::Malformed)
}

/// The algorithm a COSE key says it is for.
///
/// # Errors
///
/// [`Refusal::Malformed`] when the bytes are not one map with an `alg`.
pub(crate) fn algorithm(key: &[u8]) -> Result<i128, Refusal> {
    match whole_map(key).and_then(|mut key| key.remove(&Item::Int(3))) {
        Some(Item::Int(algorithm)) => Ok(algorithm),
        _ => Err(Refusal::Malformed),
    }
}

/// The members of the client data that the library reads too generously.
#[derive(Deserialize)]
struct ClientData<'a> {
    #[serde(borrow)]
    origin: Cow<'a, str>,
    #[serde(rename = "crossOrigin", default)]
    cross_origin: bool,
    #[serde(rename = "topOrigin", default)]
    top_origin: Option<IgnoredAny>,
}

/// Checks that the client data names `origin`, letter by letter, and no page around ours.
///
/// # Errors
///
/// [`Refusal::Origin`], or [`Refusal::Malformed`] for a ceremony in a frame and for anything that
/// is not client data.
pub(crate) fn client_data(bytes: &[u8], origin: &str) -> Result<(), Refusal> {
    let data: ClientData<'_> =
        serde_json::from_slice(bytes).map_err(|_error| Refusal::Malformed)?;
    if data.origin != origin {
        return Err(Refusal::Origin);
    }
    if data.cross_origin || data.top_origin.is_some() {
        return Err(Refusal::Malformed);
    }
    Ok(())
}

#[cfg(test)]
#[path = "format_tests.rs"]
mod tests;
