//! Property tests of the characters that do not show (#493). Which ones there are is taken from the Unicode
//! tables of the regular expressions here, never from the function that is tested.

use proptest::prelude::*;
use proptest::string::string_regex;
use stuffcloud_core::hidden_char::is_hidden_char;
use stuffcloud_core::oidc::{MAX_SHOWN_NAME_CHARS, shown_name};
use stuffcloud_core::passkey::PasskeyName;
use stuffcloud_core::smtp::is_unsafe_char;

/// Not seen, and no white space, which is cut off at the ends of a name.
const HIDDEN: &str =
    r"[[\p{Cc}\p{Cf}\p{Default_Ignorable_Code_Point}\x{2800}]--[\s\x{E0000}-\x{E0FFF}]]";
/// The block that is nearly all of them, so that the others are drawn often enough.
const PLANE_14: &str = r"[\x{E0000}-\x{E0FFF}]";
/// Seen by everybody.
const SEEN: &str = r"[^\s\p{C}\p{Zl}\p{Zp}\p{Default_Ignorable_Code_Point}\x{2800}\x{FFFD}]";
/// Not seen, but part of ordinary writing.
const WRITING: &str = r"[\x{AD}\x{600}-\x{605}\x{FE00}-\x{FE0F}\x{E0100}-\x{E01EF}]";

/// One character of a class. The class is read here, once for each test: a `&str` as a strategy is read again
/// for every character, and Miri did not get through one test in nine minutes (#372).
fn of(class: &str) -> Option<impl Strategy<Value = char> + use<>> {
    let texts = string_regex(class).ok()?;
    Some(texts.prop_filter_map("one character", |text| text.chars().next()))
}

/// A character, and whether it can be seen.
fn piece() -> Option<impl Strategy<Value = (char, bool)>> {
    Some(prop_oneof![
        4 => of(HIDDEN)?.prop_map(|c| (c, false)),
        1 => of(PLANE_14)?.prop_map(|c| (c, false)),
        2 => of(SEEN)?.prop_map(|c| (c, true)),
    ])
}

proptest! {
    #[test]
    fn hidden_is_what_unicode_says((c, seen) in piece().unwrap()) {
        prop_assert_eq!(is_hidden_char(c), !seen, "{:?}", c);
    }

    /// The rule for a text of the operator refuses nothing that is seen, and nothing that writing needs.
    #[test]
    fn a_text_of_the_operator_may_have_ordinary_writing(seen in of(SEEN).unwrap(), writing in of(WRITING).unwrap()) {
        prop_assert!(!is_unsafe_char(seen), "{:?}", seen);
        prop_assert!(!is_unsafe_char(writing), "{:?}", writing);
        let name = format!("{seen}{writing}");
        prop_assert!(PasskeyName::parse(&name).is_ok(), "{:?}", name);
    }

    /// A name of a stranger shows each hidden character as one that is seen, or nothing when it has no other.
    #[test]
    fn a_shown_name_hides_nothing(pieces in prop::collection::vec(piece().unwrap(), 0..80)) {
        let name: String = pieces.iter().map(|(c, _)| c).collect();
        let start = pieces.iter().take(MAX_SHOWN_NAME_CHARS);
        let mut expected: String = start
            .clone()
            .map(|&(c, seen)| if seen { c } else { char::REPLACEMENT_CHARACTER })
            .collect();
        if pieces.len() > MAX_SHOWN_NAME_CHARS {
            expected.push('\u{2026}');
        }
        let readable = start.clone().any(|(_, seen)| *seen);
        prop_assert_eq!(shown_name(&name), readable.then_some(expected));
    }
}
