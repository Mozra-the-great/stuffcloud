//! The form of the page that asks for the password of a site (H-19, ADR 0060), read as strictly as our own page
//! writes it: one field, percent-encoded. A client that sends anything else did not get the page from us.

use crate::account::MAX_PASSWORD_BYTES;
use crate::list_query::decode;

/// The name of the only field.
pub const PASSWORD_FIELD: &str = "password";

const CONTENT_TYPE: &[u8] = b"application/x-www-form-urlencoded";

/// The longest form that can hold a password: every byte of the longest one written as `%XX`.
pub const MAX_FORM_BYTES: usize = PASSWORD_FIELD.len() + 1 + 3 * MAX_PASSWORD_BYTES;

/// Whether these values of `Content-Type` are those of our form. Asked before the body is read.
#[must_use]
pub fn is_form(content_types: &[&[u8]]) -> bool {
    matches!(content_types, [one] if one.eq_ignore_ascii_case(CONTENT_TYPE))
}

/// The password in the body of a form. `None` when it is not our form, is empty, or is longer than any password can be
/// ([`MAX_PASSWORD_BYTES`]).
#[must_use]
pub fn password_of(body: &[u8]) -> Option<String> {
    let value = std::str::from_utf8(body)
        .ok()?
        .strip_prefix(PASSWORD_FIELD)?
        .strip_prefix('=')?;
    if value.contains(['&', '=']) {
        return None;
    }
    decode(value).filter(|password| (1..=MAX_PASSWORD_BYTES).contains(&password.len()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(body: &str) -> Option<String> {
        password_of(body.as_bytes())
    }

    #[test]
    fn a_password_is_decoded() {
        assert_eq!(read("password=secret").unwrap(), "secret");
        assert_eq!(read("password=a+b%2Bc%26d%3D%25").unwrap(), "a b+c&d=%");
        assert_eq!(read("password=%C3%A4%c3%a4").unwrap(), "\u{e4}\u{e4}");
    }

    #[test]
    fn anything_but_our_form_is_refused() {
        for body in [
            "",
            "password",
            "password=",
            "Password=a",
            "pass=a",
            " password=a",
            "password=a&password=a",
            "password=a&next=/",
            "a=b&password=a",
            "password=a=b",
            "password=%",
            "password=%4",
            "password=%zz",
            "password=%ff",
        ] {
            assert_eq!(read(body), None, "{body:?}");
        }
        assert_eq!(password_of(b"password=\xff"), None);
    }

    #[test]
    fn the_type_is_that_of_a_form() {
        assert!(is_form(&[CONTENT_TYPE]));
        assert!(is_form(&[b"Application/X-WWW-Form-Urlencoded"]));
        for types in [
            &[][..],
            &[CONTENT_TYPE, CONTENT_TYPE],
            &[b"text/plain"],
            &[b"application/x-www-form-urlencoded; charset=utf-8"],
            &[b""],
        ] {
            assert!(!is_form(types), "{types:?}");
        }
    }

    #[test]
    fn a_password_has_a_longest_length() {
        let longest = format!("password={}", "%41".repeat(MAX_PASSWORD_BYTES));
        assert_eq!(longest.len(), MAX_FORM_BYTES);
        assert_eq!(MAX_FORM_BYTES, 3081);
        assert_eq!(read(&longest).unwrap().len(), MAX_PASSWORD_BYTES);
        assert_eq!(read(&format!("{longest}%41")), None);
    }
}
