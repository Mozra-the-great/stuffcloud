//! Feeds the same bytes to `stuffcloud_core::read_once` as the body of the form that reads a text once, and as the name of a file among the marks.
//! Fails on a panic, when any body but the one of our page counts, and when a name is taken for an id that is not the one name of it: Caddy opens the
//! directory with this name.
#![no_main]

use libfuzzer_sys::fuzz_target;
use stuffcloud_core::read_once::{READ_ID_BYTES, ReadId, is_confirmed};

fuzz_target!(|data: &[u8]| {
    assert_eq!(is_confirmed(data), data == b"read=once");
    if let Ok(name) = std::str::from_utf8(data)
        && let Ok(id) = ReadId::parse(name)
    {
        assert_eq!(name.len(), 2 * READ_ID_BYTES);
        assert!(
            name.bytes()
                .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
        );
        assert_eq!(id.name(), name);
        assert!(ReadId::from_bytes(id.to_bytes()) == id);
    }
    if let Some(bytes) = data.first_chunk::<READ_ID_BYTES>() {
        let id = ReadId::from_bytes(*bytes);
        assert_eq!(id.to_bytes(), *bytes);
        assert!(ReadId::parse(&id.name()) == Ok(id));
    }
});
