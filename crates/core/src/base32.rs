//! Base32 (RFC 4648, section 6) without padding, the text form of TOTP secrets and recovery
//! codes (A-05, ADR 0020).
//!
//! Strict on purpose: the alphabet is `A-Z` and `2-7`, upper case only, no padding, and the
//! spare bits of the last symbol must be zero, so every byte string has exactly one text and
//! every text decodes to at most one byte string ([`decode`] of [`encode`] is the identity, and
//! `encode(decode(text))` is `text` for every text that decodes). Callers that accept typed
//! input (recovery codes) normalise it first.
//!
//! The functions work on a vector of bits: slower than shifting a register, but there is no
//! arithmetic to get wrong, and the inputs are a few dozen bytes. The bits are overwritten when they
//! are dropped, because most inputs are secrets.

use zeroize::Zeroizing;

/// The alphabet: the value of a symbol is its position.
const ALPHABET: &[u8; 32] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";

/// The bits of a byte, most significant first.
const BYTE_BITS: [u8; 8] = [7, 6, 5, 4, 3, 2, 1, 0];

/// The bits of a symbol, most significant first.
const SYMBOL_BITS: [u8; 5] = [4, 3, 2, 1, 0];

/// The value (0 to 31) of a symbol, or `None` for any other byte.
fn value(symbol: u8) -> Option<u8> {
    match symbol {
        b'A'..=b'Z' => Some(symbol.wrapping_sub(b'A')),
        b'2'..=b'7' => Some(symbol.wrapping_sub(b'2').wrapping_add(26)),
        _ => None,
    }
}

/// The text of `bytes`: `ceil(8 * len / 5)` symbols.
#[must_use]
pub fn encode(bytes: &[u8]) -> String {
    let mut bits = Zeroizing::new(Vec::with_capacity(bytes.len().saturating_mul(8)));
    for byte in bytes {
        bits.extend(BYTE_BITS.iter().map(|shift| (byte >> shift) & 1));
    }
    let (groups, rest) = bits.as_chunks::<5>();
    let mut out = String::with_capacity(bytes.len().saturating_mul(8).div_ceil(5));
    for group in groups {
        out.push(symbol(*group));
    }
    if !rest.is_empty() {
        let mut last = [0_u8; 5];
        for (slot, bit) in last.iter_mut().zip(rest) {
            *slot = *bit;
        }
        out.push(symbol(last));
    }
    out
}

/// The symbol of five bits, most significant first.
fn symbol(group: [u8; 5]) -> char {
    let index = group.iter().fold(0_usize, |acc, bit| {
        acc.wrapping_mul(2).wrapping_add(usize::from(*bit))
    });
    char::from(*ALPHABET.get(index).unwrap_or(&b'A'))
}

/// The bytes of `text`, or `None` when it is not canonical base32: another symbol (lower case,
/// padding, a space), a length no byte string has, or spare bits that are not zero.
#[must_use]
pub fn decode(text: &str) -> Option<Vec<u8>> {
    let mut bits = Zeroizing::new(Vec::with_capacity(text.len().saturating_mul(5)));
    for symbol in text.bytes() {
        let value = value(symbol)?;
        bits.extend(SYMBOL_BITS.iter().map(|shift| (value >> shift) & 1));
    }
    let (groups, rest) = bits.as_chunks::<8>();
    // The spare bits are fewer than a whole symbol (5) and all zero.
    if rest.len() >= 5 || rest.iter().any(|bit| *bit != 0) {
        return None;
    }
    Some(
        groups
            .iter()
            .map(|group| {
                group
                    .iter()
                    .fold(0_u8, |acc, bit| acc.wrapping_mul(2).wrapping_add(*bit))
            })
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// RFC 4648, section 10, without the padding.
    const VECTORS: [(&str, &str); 7] = [
        ("", ""),
        ("f", "MY"),
        ("fo", "MZXQ"),
        ("foo", "MZXW6"),
        ("foob", "MZXW6YQ"),
        ("fooba", "MZXW6YTB"),
        ("foobar", "MZXW6YTBOI"),
    ];

    #[test]
    fn the_vectors_of_rfc_4648() {
        for (plain, text) in VECTORS {
            assert_eq!(encode(plain.as_bytes()), text, "{plain:?}");
            assert_eq!(decode(text).as_deref(), Some(plain.as_bytes()), "{text:?}");
        }
    }

    #[test]
    fn every_symbol_has_its_value() {
        assert_eq!(value(b'A'), Some(0));
        assert_eq!(value(b'Z'), Some(25));
        assert_eq!(value(b'2'), Some(26));
        assert_eq!(value(b'7'), Some(31));
        for refused in [b'0', b'1', b'8', b'9', b'a', b'z', b'=', b' ', b'-', 0, 255] {
            assert_eq!(value(refused), None, "{refused}");
        }
        // The alphabet and the values agree.
        for (index, symbol) in ALPHABET.iter().enumerate() {
            assert_eq!(value(*symbol), u8::try_from(index).ok());
        }
    }

    #[test]
    fn all_zero_and_all_one_bytes() {
        assert_eq!(encode(&[0; 5]), "AAAAAAAA");
        assert_eq!(encode(&[255; 5]), "77777777");
        assert_eq!(decode("77777777"), Some(vec![255; 5]));
        assert_eq!(encode(&[255]), "74");
        assert_eq!(decode("74"), Some(vec![255]));
    }

    #[test]
    fn text_that_is_not_canonical_is_refused() {
        for refused in [
            "mzxw6ytb",     // lower case
            "MZXW6YTB====", // padding
            "MZXW 6YTB",    // a space
            "MZXW-6YTB",    // a hyphen
            "A",            // 5 bits are no byte
            "AAA",          // 15 bits: a byte and 7 spare bits
            "AAAAAA",       // 30 bits: 3 bytes and 6 spare bits
            "MZ",           // spare bits of the last symbol are not zero ("MY" is the text)
            "M1",           // not in the alphabet
            "\u{ff21}",     // a full-width A
        ] {
            assert_eq!(decode(refused), None, "{refused:?}");
        }
        // The lengths that do decode: 0, 2, 4, 5, 7 symbols modulo 8.
        for length in 0..=24_usize {
            let text = "A".repeat(length);
            let decodes = matches!(length % 8, 0 | 2 | 4 | 5 | 7);
            assert_eq!(decode(&text).is_some(), decodes, "{length}");
        }
    }
}
