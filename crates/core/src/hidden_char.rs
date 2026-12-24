//! Characters that do not show: control characters, line separators, and what Unicode calls format
//! characters and default ignorable code points. With them two texts look the same and are not, or a text
//! looks empty and is not (#493).
//!
//! There are two rules. [`is_hidden_char`] is for a text of a stranger that is shown to somebody who decides
//! by it. [`is_unsafe_char`](crate::smtp::is_unsafe_char) is for a text that its owner or an admin typed: it
//! lets through what ordinary writing has ([`belongs_to_writing`]).

/// Format characters (`General_Category=Cf`), `Default_Ignorable_Code_Point=Yes`, and U+2800, the empty
/// Braille pattern, which is neither but as empty as a space: 4207 code points, in order.
///
/// Source: the Unicode Character Database 18.0.0, `extracted/DerivedGeneralCategory.txt` and
/// `DerivedCoreProperties.txt` (`https://www.unicode.org/Public/18.0.0/ucd/`); 17.0.0 has the same ones.
const NOT_SHOWN: &[(char, char)] = &[
    ('\u{AD}', '\u{AD}'),
    ('\u{34F}', '\u{34F}'),
    ('\u{600}', '\u{605}'),
    ('\u{61C}', '\u{61C}'),
    ('\u{6DD}', '\u{6DD}'),
    ('\u{70F}', '\u{70F}'),
    ('\u{890}', '\u{891}'),
    ('\u{8E2}', '\u{8E2}'),
    ('\u{115F}', '\u{1160}'),
    ('\u{17B4}', '\u{17B5}'),
    ('\u{180B}', '\u{180F}'),
    ('\u{200B}', '\u{200F}'),
    ('\u{202A}', '\u{202E}'),
    ('\u{2060}', '\u{206F}'),
    ('\u{2800}', '\u{2800}'),
    ('\u{3164}', '\u{3164}'),
    ('\u{FE00}', '\u{FE0F}'),
    ('\u{FEFF}', '\u{FEFF}'),
    ('\u{FFA0}', '\u{FFA0}'),
    ('\u{FFF0}', '\u{FFFB}'),
    ('\u{110BD}', '\u{110BD}'),
    ('\u{110CD}', '\u{110CD}'),
    ('\u{13430}', '\u{1343F}'),
    ('\u{1BCA0}', '\u{1BCA3}'),
    ('\u{1D173}', '\u{1D17A}'),
    ('\u{E0000}', '\u{E0FFF}'),
];

/// The part of [`NOT_SHOWN`] that people write without meaning to hide anything.
const WRITING: &[(char, char)] = &[
    // The soft hyphen: texts that were copied from a page or a word processor have it.
    ('\u{AD}', '\u{AD}'),
    // Signs of Arabic, Syriac, Kaithi and Egyptian hieroglyphs: format characters that are drawn.
    ('\u{600}', '\u{605}'),
    ('\u{6DD}', '\u{6DD}'),
    ('\u{70F}', '\u{70F}'),
    ('\u{890}', '\u{891}'),
    ('\u{8E2}', '\u{8E2}'),
    ('\u{110BD}', '\u{110BD}'),
    ('\u{110CD}', '\u{110CD}'),
    ('\u{13430}', '\u{1343F}'),
    // Variation selectors: they choose the form of the character before them. The keyboards of phones put
    // U+FE0F into many emoji, and names in Japanese have the ones of plane 14.
    ('\u{180B}', '\u{180D}'),
    ('\u{180F}', '\u{180F}'),
    ('\u{FE00}', '\u{FE0F}'),
    ('\u{E0100}', '\u{E01EF}'),
];

fn is_in(ranges: &[(char, char)], c: char) -> bool {
    ranges
        .iter()
        .any(|&(first, last)| (first..=last).contains(&c))
}

/// Whether a character does not show, or can turn the text around it or end its line: a control character, a
/// line or paragraph separator, a format character, a default ignorable one or the empty Braille pattern.
#[must_use]
pub fn is_hidden_char(c: char) -> bool {
    c.is_control() || matches!(c, '\u{2028}' | '\u{2029}') || is_in(NOT_SHOWN, c)
}

/// Whether a character that [`is_hidden_char`] finds belongs to ordinary writing all the same.
#[must_use]
pub(crate) fn belongs_to_writing(c: char) -> bool {
    is_in(WRITING, c)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The last character before a range and the first one after it are not in it, unless the next range has it.
    #[test]
    fn the_ranges_are_in_order_and_end_where_they_should() {
        for ranges in [NOT_SHOWN, WRITING] {
            assert!(ranges.iter().all(|(first, last)| first <= last));
        }
        assert!(NOT_SHOWN.is_sorted_by(|(_, last), (first, _)| last < first));
        for &(first, last) in NOT_SHOWN {
            assert!(is_hidden_char(first) && is_hidden_char(last), "{first:?}");
            let outside = [
                char::from_u32(u32::from(first).saturating_sub(1)),
                char::from_u32(u32::from(last).saturating_add(1)),
            ];
            for c in outside.into_iter().flatten() {
                assert!(!is_in(NOT_SHOWN, c), "{c:?}");
            }
        }
    }

    /// The number of code points in the source files, so that no range is lost or cut short.
    #[test]
    fn as_many_as_the_database_of_unicode_has() {
        let all: usize = NOT_SHOWN
            .iter()
            .map(|&(first, last)| (first..=last).count())
            .sum();
        assert_eq!(all, 4207);
    }

    #[test]
    fn what_shows_is_not_hidden() {
        for c in [
            'a', ' ', '\u{A0}', '\u{E9}', '\u{3000}', '\u{2801}', '\u{FFFD}',
        ] {
            assert!(!is_hidden_char(c), "{c:?}");
        }
        for c in ['\0', '\n', '\u{7F}', '\u{85}', '\u{2028}', '\u{2029}'] {
            assert!(is_hidden_char(c), "{c:?}");
        }
    }

    #[test]
    fn writing_is_a_part_of_what_does_not_show() {
        for c in WRITING.iter().flat_map(|&(first, last)| first..=last) {
            assert!(is_hidden_char(c) && belongs_to_writing(c), "{c:?}");
        }
        for c in [
            'a',
            '\u{34F}',
            '\u{180E}',
            '\u{200D}',
            '\u{2800}',
            '\u{E00FF}',
            '\u{E01F0}',
        ] {
            assert!(!belongs_to_writing(c), "{c:?}");
        }
    }
}
