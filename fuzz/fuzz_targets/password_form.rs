//! Feeds the first line as `Content-Type` and the rest as the body to `stuffcloud_core::password_form`. Fails on a panic
//! and when an accepted form breaks a rule: it has our type, one field and nothing after it, a password that is not empty and
//! not too long, and the same password written with every byte escaped gives the same.
#![no_main]

use std::fmt::Write as _;

use libfuzzer_sys::fuzz_target;
use stuffcloud_core::account::MAX_PASSWORD_BYTES;
use stuffcloud_core::password_form::{MAX_FORM_BYTES, is_form, password_of};

fuzz_target!(|data: &[u8]| {
    let at = data.iter().position(|byte| *byte == b'\n').unwrap_or(0);
    let (kind, body) = data.split_at(at);
    let body = body.strip_prefix(b"\n").unwrap_or(body);
    assert!(!is_form(&[]) && !is_form(&[kind, kind]));
    if is_form(&[kind]) {
        assert!(kind.eq_ignore_ascii_case(b"application/x-www-form-urlencoded"));
    }
    let Some(password) = password_of(body) else {
        return;
    };
    assert!(body.len() <= MAX_FORM_BYTES);
    assert!(body.starts_with(b"password="));
    assert!(!body.contains(&b'&'));
    assert!(!password.is_empty() && password.len() <= MAX_PASSWORD_BYTES);
    let mut again = String::from("password=");
    for byte in password.bytes() {
        write!(again, "%{byte:02X}").unwrap();
    }
    assert_eq!(password_of(again.as_bytes()), Some(password));
});
