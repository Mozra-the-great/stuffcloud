//! What always holds for passwords that are easy to guess (#513, ADR 0076).

use proptest::prelude::*;
use stuffcloud_core::easy_password::easy_to_guess;

/// Words of which no part is listed.
const UNKNOWN: [&str; 8] = [
    "quokka",
    "marmalade",
    "pelican",
    "trombone",
    "lichen",
    "zeugma",
    "obelisk",
    "kumquat",
];

/// What somebody writes in another way and means the same.
fn written_otherwise(text: &str, how: u8) -> String {
    match how {
        0 => text.to_uppercase(),
        1 => text.replace('o', "0"),
        2 => text.replace('a', "@"),
        3 => text.replace('e', "3"),
        // Full width.
        4 => text
            .chars()
            .map(|c| {
                char::from_u32(u32::from(c).wrapping_add(0xfee0))
                    .filter(|_| c.is_ascii_graphic())
                    .unwrap_or(c)
            })
            .collect(),
        // With an accent on every vowel.
        _ => text.replace('a', "a\u{301}").replace('o', "\u{f6}"),
    }
}

proptest! {
    #[test]
    fn no_text_breaks_it(password in "\\PC{0,300}", names in proptest::collection::vec("\\PC{0,40}", 0..4)) {
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        let _verdict = easy_to_guess(&password, &names);
    }

    /// A longer password of pieces that are guessed is still one.
    #[test]
    fn a_word_with_an_ending_is_easy_however_it_is_written(
        word in prop_oneof![Just("password"), Just("monkey"), Just("dragon"), Just("quokka")],
        times in 1_usize..4,
        ending in "[0-9!?#]{0,4}",
        how in 0_u8..6,
    ) {
        let plain = word.repeat(times);
        let password = format!("{}{ending}", written_otherwise(&plain, how));
        prop_assert!(easy_to_guess(&password, &["quokka.example"]), "{}", password);
    }

    /// The rule against false positives: a word that is not listed is enough, whatever is around it.
    #[test]
    fn one_unknown_word_is_enough(
        unknown in proptest::sample::select(&UNKNOWN),
        before in prop_oneof![Just(""), Just("password "), Just("monkey-"), Just("2026"), Just("the best ")],
        after in prop_oneof![Just(""), Just(" password"), Just("-monkey"), Just("1234"), Just(" admin 1!")],
        how in 0_u8..6,
    ) {
        let password = format!("{before}{}{after}", written_otherwise(unknown, how));
        prop_assert!(!easy_to_guess(&password, &["cloud.example.org", "alice"]), "{}", password);
    }

    /// A name can only make more passwords easy.
    #[test]
    fn a_name_never_makes_a_password_better(password in "[a-c1-3 -]{0,14}", name in "[a-c]{0,5}") {
        if easy_to_guess(&password, &[]) {
            prop_assert!(easy_to_guess(&password, &[&name]));
        }
    }

    #[test]
    fn a_name_too_short_changes_nothing(password in "[a-c1-3 -]{0,14}", name in "[a-c]{0,2}") {
        prop_assert_eq!(easy_to_guess(&password, &[&name]), easy_to_guess(&password, &[]));
    }
}
