//! Feeds arbitrary bytes to the parsers of the API token building blocks (A-08): the token
//! secret (what a client sends after `Bearer `), the token name (a URL path segment), the
//! expiry timestamp and the writable token document. Fails on a panic and when a verdict breaks
//! a rule of `stuffcloud_core::api_token`: an accepted secret prints back to exactly the bytes
//! it was parsed from, starts with `sct_` and has a visible prefix that is its own first twelve
//! bytes; a refused one says the truth about why (length, prefix, the first bad hex digit) and
//! the message never repeats the input; an accepted name is kept byte for byte and is safe in a
//! path; an accepted timestamp formats back to its text; an accepted document stores to a form
//! that is valid and stable.
#![no_main]

use libfuzzer_sys::fuzz_target;
use stuffcloud_core::api_token::{
    ApiSecret, SECRET_LEN, SECRET_PREFIX, SecretError, TokenName, TokenSpec, format_timestamp,
    is_visible_prefix, parse_timestamp,
};
use stuffcloud_core::body::{Writable, parse_writable};

fuzz_target!(|data: &[u8]| {
    match ApiSecret::parse(data) {
        Ok(secret) => {
            let text = secret.expose();
            assert_eq!(text.as_bytes(), data);
            let prefix = secret.visible_prefix();
            assert!(is_visible_prefix(&prefix));
            assert_eq!(prefix.as_bytes(), &data[..12]);
            assert!(!format!("{secret:?}").contains(&text[4..]));
        }
        Err(error) => {
            match error {
                SecretError::WrongLength(length) => {
                    assert_eq!(length, data.len());
                    assert_ne!(length, SECRET_LEN);
                }
                SecretError::MissingPrefix => {
                    assert_eq!(data.len(), SECRET_LEN);
                    assert!(!data.starts_with(SECRET_PREFIX.as_bytes()));
                }
                SecretError::InvalidCharacter(index) => {
                    assert_eq!(data.len(), SECRET_LEN);
                    assert!(data.starts_with(SECRET_PREFIX.as_bytes()));
                    assert!(index >= SECRET_PREFIX.len() && index < SECRET_LEN);
                    assert!(!matches!(data[index], b'0'..=b'9' | b'a'..=b'f'));
                    assert!(
                        data[SECRET_PREFIX.len()..index]
                            .iter()
                            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
                    );
                }
            }
            if data.len() >= SECRET_LEN {
                if let Ok(text) = std::str::from_utf8(data) {
                    assert!(!error.to_string().contains(text));
                }
            }
        }
    }
    let Ok(text) = std::str::from_utf8(data) else {
        return;
    };
    if let Ok(name) = TokenName::parse(text) {
        assert_eq!(name.as_str(), text);
        assert!(!text.is_empty() && text.len() <= 64);
        assert!(text.bytes().all(|byte| byte.is_ascii_lowercase()
            || byte.is_ascii_digit()
            || b"._-".contains(&byte)));
        assert!(text.as_bytes()[0].is_ascii_alphanumeric());
    }
    if let Ok(millis) = parse_timestamp(text) {
        assert!(millis >= 0);
        assert_eq!(millis % 1000, 0);
        assert_eq!(format_timestamp(millis).as_deref(), Some(text));
    }
    if let Ok(document) = parse_writable::<TokenSpec>(data) {
        assert_eq!(document.validate(), Vec::new());
        let stored = TokenSpec::of(&document.scope_set(), document.expiry());
        assert_eq!(stored.validate(), Vec::new());
        assert_eq!(stored.scope_set(), document.scope_set());
        assert_eq!(stored.expiry(), document.expiry());
        assert_eq!(stored.scopes.len(), document.scopes.len());
        assert_eq!(TokenSpec::of(&stored.scope_set(), stored.expiry()), stored);
    }
});
