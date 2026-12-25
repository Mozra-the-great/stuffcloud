//! The one way for a text into the page.

use std::fmt::Write as _;

/// Writes `text` so that a browser shows it and takes no part of it for markup, in the content of an element as well as in a
/// quoted attribute. Characters that a browser would drop or change are shown by a sign for them.
pub(crate) fn push_text(html: &mut String, text: &str) {
    for c in text.chars() {
        match c {
            '&' => html.push_str("&amp;"),
            '<' => html.push_str("&lt;"),
            '>' => html.push_str("&gt;"),
            '"' => html.push_str("&#34;"),
            '\'' => html.push_str("&#39;"),
            // They turn the direction of what comes after them, so that code looks different from what it does.
            '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' => {
                let _ = write!(html, "⟦U+{:04X}⟧", u32::from(c));
            }
            other => html.push(shown(other)),
        }
    }
}

/// The character that stands on the page for `c`: control characters have a picture of their own in Unicode.
fn shown(c: char) -> char {
    match c {
        '\t' | '\n' => c,
        '\0'..='\x1f' => char::from_u32(u32::from(c).saturating_add(0x2400))
            .unwrap_or(char::REPLACEMENT_CHARACTER),
        '\x7f' => '\u{2421}',
        '\u{80}'..='\u{9f}' => char::REPLACEMENT_CHARACTER,
        _ => c,
    }
}

/// `text` with one kind of line end, as a browser reads it.
pub(crate) fn one_line_end(text: &str) -> String {
    text.replace("\r\n", "\n").replace('\r', "\n")
}

/// Writes a name as a part of an address: everything but letters, digits and `-._~` as `%xx`.
pub(crate) fn push_address_part(html: &mut String, name: &str) {
    for byte in name.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
            html.push(char::from(byte));
        } else {
            // Writing to a `String` cannot fail.
            let _ = write!(html, "%{byte:02X}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn escaped(text: &str) -> String {
        let mut html = String::new();
        push_text(&mut html, text);
        html
    }

    #[test]
    fn nothing_that_means_something_in_html_is_left() {
        assert_eq!(
            escaped("<a b=\"c\" d='e'>&lt;"),
            "&lt;a b=&#34;c&#34; d=&#39;e&#39;&gt;&amp;lt;"
        );
        assert_eq!(
            escaped("plain, ä 日 🦀\u{200f}\n\t"),
            "plain, ä 日 🦀\u{200f}\n\t"
        );
    }

    #[test]
    fn control_characters_are_shown() {
        assert_eq!(escaped("\0\u{1}\u{8}\u{b}\u{c}\r\x1b\x1f "), "␀␁␈␋␌␍␛␟ ");
        assert_eq!(
            escaped("~\x7f\u{80}\u{9f}\u{a0}"),
            "~␡\u{fffd}\u{fffd}\u{a0}"
        );
    }

    #[test]
    fn what_turns_the_direction_is_shown() {
        assert_eq!(
            escaped("a\u{202a}\u{202e}b\u{2066}\u{2069}"),
            "a⟦U+202A⟧⟦U+202E⟧b⟦U+2066⟧⟦U+2069⟧"
        );
        assert_eq!(
            escaped("\u{2029}\u{202f}\u{2065}\u{206a}"),
            "\u{2029}\u{202f}\u{2065}\u{206a}"
        );
    }

    #[test]
    fn every_line_end_is_the_same() {
        assert_eq!(
            one_line_end("a\r\nb\rc\nd\r\r\n\n\re"),
            "a\nb\nc\nd\n\n\n\ne"
        );
    }

    #[test]
    fn a_part_of_an_address_has_no_sign_of_its_own() {
        let mut html = String::new();
        push_address_part(&mut html, "aZ09-._~ %#?&'\"<{[ä/");
        assert_eq!(html, "aZ09-._~%20%25%23%3F%26%27%22%3C%7B%5B%C3%A4%2F");
    }
}
