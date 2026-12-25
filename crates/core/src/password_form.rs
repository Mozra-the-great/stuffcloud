//! The form of the page that asks for the password of a site (H-19, ADR 0060), read as strictly as our own page
//! writes it: one field, percent-encoded. A client that sends anything else did not get the page from us.

use crate::account::MAX_PASSWORD_BYTES;
use crate::list_query::decode;

/// The name of the only field.
pub const PASSWORD_FIELD: &str = "password";

const CONTENT_TYPE: &[u8] = b"application/x-www-form-urlencoded";

/// The password in a form with these `Content-Type` values. `None` when it is not our form, is empty, or is longer than
/// any password can be ([`MAX_PASSWORD_BYTES`]).
#[must_use]
pub fn password_of(content_types: &[&[u8]], body: &[u8]) -> Option<String> {
    let [one] = content_types else {
        return None;
    };
    if !one.eq_ignore_ascii_case(CONTENT_TYPE) {
        return None;
    }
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
        password_of(&[CONTENT_TYPE], body.as_bytes())
    }

    #[test]
    fn a_password_is_decoded() {
        assert_eq!(read("password=secret").unwrap(), "secret");
        assert_eq!(read("password=a+b%2Bc%26d%3D%25").unwrap(), "a b+c&d=%");
        assert_eq!(read("password=%C3%A4%c3%a4").unwrap(), "\u{e4}\u{e4}");
        assert_eq!(
            password_of(&[b"Application/X-WWW-Form-Urlencoded"], b"password=x").unwrap(),
            "x"
        );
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
        assert_eq!(password_of(&[CONTENT_TYPE], b"password=\xff"), None);
    }

    #[test]
    fn the_type_is_that_of_a_form() {
        for types in [
            &[][..],
            &[CONTENT_TYPE, CONTENT_TYPE],
            &[b"text/plain"],
            &[b"application/x-www-form-urlencoded; charset=utf-8"],
            &[b""],
        ] {
            assert_eq!(password_of(types, b"password=a"), None);
        }
    }

    #[test]
    fn a_password_has_a_longest_length() {
        let longest = format!("password={}", "%41".repeat(MAX_PASSWORD_BYTES));
        assert_eq!(read(&longest).unwrap().len(), MAX_PASSWORD_BYTES);
        assert_eq!(read(&format!("{longest}%41")), None);
    }
}
