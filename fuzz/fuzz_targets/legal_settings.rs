//! Feeds arbitrary bytes to the `PUT` body parser with the `legal` settings group, whose texts every
//! visitor sees. Fails on a panic, on an accepted text that hides or turns characters around, and on an
//! accepted address that is more than one plain address.
#![no_main]

use libfuzzer_sys::fuzz_target;
use stuffcloud_core::account::Email;
use stuffcloud_core::body::{Writable, canonical, parse_writable};
use stuffcloud_core::legal::{Legal, MAX_ADDITIONS_CHARS, MAX_IMPRINT_CHARS};
use stuffcloud_core::smtp::is_unsafe_char;

fuzz_target!(|data: &[u8]| {
    let Ok(parsed) = parse_writable::<Legal>(data) else {
        return;
    };
    assert_eq!(parsed.validate(), Vec::new());
    for (text, max) in [
        (&parsed.imprint, MAX_IMPRINT_CHARS),
        (&parsed.privacy_additions_en, MAX_ADDITIONS_CHARS),
        (&parsed.privacy_additions_de, MAX_ADDITIONS_CHARS),
    ] {
        assert!(text.chars().count() <= max);
        assert_eq!(text.trim(), text);
        assert!(!text.chars().any(|c| c != '\n' && is_unsafe_char(c)));
    }
    assert!(parsed.abuse_email.is_empty() || Email::parse(&parsed.abuse_email).is_ok());
    let again: Legal = parse_writable(canonical(&parsed).as_bytes()).unwrap();
    assert_eq!(again, parsed);
});
