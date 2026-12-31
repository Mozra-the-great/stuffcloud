//! Feeds arbitrary bytes to the blocklist: a key, then what it is compared with. Fails on a panic, when an accepted key is not written as it was
//! read, or when the comparison of a file depends on the pieces it arrives in.
#![no_main]

use libfuzzer_sys::fuzz_target;
use stuffcloud_core::blocklist::{Blocklist, EntryKey, Scan};
use stuffcloud_core::path::SafeRelPath;

/// The hash of a file that arrives in pieces of `size` bytes, and whether it has a text that is blocked.
fn scanned(list: &Blocklist, content: &[u8], size: usize) -> ([u8; 32], bool) {
    let mut scan = Scan::new(list);
    for piece in content.chunks(size) {
        scan.read(piece);
    }
    let found = scan.found_text();
    (scan.finish(), found)
}

fuzz_target!(|data: &[u8]| {
    let mut parts = data.splitn(2, |byte| *byte == b'\n');
    let (key, content) = (
        parts.next().unwrap_or_default(),
        parts.next().unwrap_or_default(),
    );
    let Some(Ok(key)) = std::str::from_utf8(key).ok().map(EntryKey::parse) else {
        return;
    };
    assert_eq!(EntryKey::parse(&key.to_string()).as_ref(), Ok(&key));
    let list = Blocklist::new([key.clone()]);
    let whole = scanned(&list, content, content.len().max(1));
    assert_eq!(scanned(&list, content, 1), whole);
    assert_eq!(scanned(&list, content, 7), whole);
    assert_eq!(
        list.blocks_digest(&whole.0),
        key == EntryKey::Sha256(whole.0)
    );
    match &key {
        EntryKey::Text(text) => {
            let (text, content) = (text.as_bytes(), content.to_ascii_lowercase());
            assert_eq!(
                whole.1,
                content.windows(text.len()).any(|part| part == text)
            );
        }
        EntryKey::Path(pattern) => {
            assert!(!whole.1);
            let path = std::str::from_utf8(content).ok();
            if let Some(path) = path.and_then(|path| SafeRelPath::parse(path).ok()) {
                let lower = path.as_ref().to_ascii_lowercase();
                if !pattern.contains('*') {
                    assert_eq!(list.blocks_path(&path), lower == *pattern);
                } else if list.blocks_path(&path) {
                    assert!(pattern.split('*').all(|part| lower.contains(part)));
                }
            }
        }
        EntryKey::Sha256(_) => assert!(!whole.1),
    }
});
