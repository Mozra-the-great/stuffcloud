//! Properties of the blocklist (H-11, #55, ADR 0084).

#![expect(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    reason = "test code: a panic is a failed test, and the generated inputs are ASCII and bounded so the sums cannot overflow"
)]

use proptest::prelude::*;
use sha2::{Digest as _, Sha256};
use stuffcloud_core::blocklist::{Blocklist, EntryKey, Scan};
use stuffcloud_core::path::SafeRelPath;

/// Whether `pattern` matches `text`, as it is defined and not as it is computed.
fn matches(pattern: &[u8], text: &[u8]) -> bool {
    let mut reached = vec![false; text.len() + 1];
    reached[0] = true;
    for part in pattern {
        if *part == b'*' {
            for at in 1..reached.len() {
                reached[at] = reached[at] || reached[at - 1];
            }
        } else {
            for at in (1..reached.len()).rev() {
                reached[at] = reached[at - 1] && text[at - 1] == *part;
            }
            reached[0] = false;
        }
    }
    reached[text.len()]
}

fn only(key: &str) -> Blocklist {
    Blocklist::new([EntryKey::parse(key).unwrap()])
}

proptest! {
    #[test]
    fn a_key_reads_as_it_is_written(key in "(sha256|path|text|other):[a-cA-C*/. ]{0,30}|sha256:[0-9a-f]{64}|.*") {
        if let Ok(parsed) = EntryKey::parse(&key) {
            prop_assert_eq!(parsed.to_string(), key);
        }
    }

    #[test]
    fn a_pattern_matches_what_its_definition_says(
        // At least four bytes besides `*`, at most eight `*`, and no two in a row: always an entry.
        pattern in r"(\*?[ab/]){4,7}\*?",
        path in "[abAB]{1,6}(/[abAB]{1,6}){0,2}",
    ) {
        let key = format!("path:{pattern}");
        let path = SafeRelPath::parse(&path).unwrap();
        let expected = matches(pattern.as_bytes(), path.as_ref().to_ascii_lowercase().as_bytes());
        prop_assert_eq!(only(&key).blocks_path(&path), expected);
    }

    /// However a file arrives in pieces, the text in it is found, and its hash is the same.
    #[test]
    fn pieces_change_nothing(
        content in "[abAB]{0,60}",
        text in "[ab]{8,10}",
        cuts in prop::collection::vec(0_usize..60, 0..8),
    ) {
        let list = only(&format!("text:{text}"));
        let mut scan = Scan::new(&list);
        let mut cuts: Vec<usize> = cuts.into_iter().map(|cut| cut.min(content.len())).collect();
        cuts.extend([0, content.len()]);
        cuts.sort_unstable();
        for piece in cuts.windows(2) {
            scan.read(&content.as_bytes()[piece[0]..piece[1]]);
        }
        prop_assert_eq!(scan.found_text(), content.to_ascii_lowercase().contains(&text));
        let digest: [u8; 32] = Sha256::digest(content.as_bytes()).into();
        prop_assert_eq!(scan.finish(), digest);
        prop_assert!(Blocklist::new([EntryKey::Sha256(digest)]).blocks_digest(&digest));
    }
}
