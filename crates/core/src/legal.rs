//! The settings group `legal` (A-12, ADR 0044): what the operator of an instance says about themselves.
//!
//! The web app shows it to every visitor on the pages "Imprint and contact" and "Privacy". The texts are
//! plain text: nothing in them is markup, a line break is a line break, and characters that hide or turn
//! text around are refused. An empty field means "not given": the pages leave it out.

use serde::{Deserialize, Serialize};

use crate::account::Email;
use crate::body::{Rule, Writable};
use crate::field::{FieldError, FieldErrorCode, JsonPointer};
use crate::smtp::is_unsafe_char;

/// Most characters of [`Legal::imprint`].
pub const MAX_IMPRINT_CHARS: usize = 4000;

/// Most characters of each of the two additions to the privacy page.
pub const MAX_ADDITIONS_CHARS: usize = 10_000;

/// Settings group `legal`. A group that was never written means that every field is empty. Its `GET` is
/// public: the pages show it to visitors who are not signed in.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(deny_unknown_fields)]
pub struct Legal {
    /// Who runs the instance and how to reach them: plain text with line breaks, at most 4000
    /// characters. Empty: not given.
    #[cfg_attr(
        feature = "openapi",
        schema(
            max_length = 4000,
            example = "Example Operator\n1 Example Street\ncontact@example.com"
        )
    )]
    pub imprint: String,
    /// The e-mail address for reports of misuse. Empty: not given.
    #[cfg_attr(
        feature = "openapi",
        schema(max_length = 254, example = "abuse@example.com")
    )]
    pub abuse_email: String,
    /// What the operator adds to the privacy page, in English: plain text with line breaks, at most
    /// 10000 characters. Empty: nothing.
    #[cfg_attr(
        feature = "openapi",
        schema(
            max_length = 10000,
            example = "The reverse proxy keeps its log for 7 days."
        )
    )]
    pub privacy_additions_en: String,
    /// The same in German.
    #[cfg_attr(
        feature = "openapi",
        schema(
            max_length = 10000,
            example = "Der Reverse-Proxy bewahrt sein Protokoll 7 Tage auf."
        )
    )]
    pub privacy_additions_de: String,
}

/// What is wrong with a text of at most `max` characters; `None` when it is empty or fine.
fn text_problem(text: &str, max: usize) -> Option<String> {
    if text.chars().count() > max {
        Some(format!("the text must have at most {max} characters"))
    } else if text.trim() != text {
        Some("the text must not start or end with white space".to_owned())
    } else if text.chars().any(|c| c != '\n' && is_unsafe_char(c)) {
        Some(
            "the text has a control or invisible formatting character (a line break is a line feed alone)"
                .to_owned(),
        )
    } else {
        None
    }
}

impl Legal {
    /// Name of the settings group in URLs and configuration files.
    pub const GROUP: &'static str = "legal";

    /// Every field is empty or valid.
    fn check(&self) -> Vec<FieldError> {
        let email = if self.abuse_email.is_empty() {
            None
        } else {
            Email::parse(&self.abuse_email)
                .err()
                .map(|error| error.to_string())
        };
        [
            ("imprint", text_problem(&self.imprint, MAX_IMPRINT_CHARS)),
            ("abuse_email", email),
            (
                "privacy_additions_en",
                text_problem(&self.privacy_additions_en, MAX_ADDITIONS_CHARS),
            ),
            (
                "privacy_additions_de",
                text_problem(&self.privacy_additions_de, MAX_ADDITIONS_CHARS),
            ),
        ]
        .into_iter()
        .filter_map(|(field, problem)| {
            problem.map(|detail| {
                FieldError::new(
                    JsonPointer::root().key(field),
                    FieldErrorCode::InvalidValue,
                    detail,
                )
            })
        })
        .collect()
    }
}

impl Writable for Legal {
    const FIELDS: &'static [&'static str] = &[
        "imprint",
        "abuse_email",
        "privacy_additions_en",
        "privacy_additions_de",
    ];
    const RULES: &'static [Rule<Self>] = &[Self::check];
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::body::{canonical, parse_writable};

    const LONG: &str = "the text must have at most 4000 characters";
    const LONG_ADDITIONS: &str = "the text must have at most 10000 characters";
    const EDGES: &str = "the text must not start or end with white space";
    const HIDDEN: &str = "the text has a control or invisible formatting character (a line break is a line feed alone)";

    fn imprint(text: &str) -> Legal {
        Legal {
            imprint: text.to_owned(),
            ..Legal::default()
        }
    }

    fn found(legal: &Legal) -> Vec<(String, String)> {
        legal
            .validate()
            .into_iter()
            .map(|error| {
                assert_eq!(error.code, FieldErrorCode::InvalidValue);
                (error.pointer.as_str().to_owned(), error.detail)
            })
            .collect()
    }

    #[test]
    fn every_field_is_empty_by_default_and_that_is_valid() {
        assert_eq!(Legal::GROUP, "legal");
        assert_eq!(found(&Legal::default()), []);
        assert_eq!(
            canonical(&Legal::default()),
            r#"{"imprint":"","abuse_email":"","privacy_additions_en":"","privacy_additions_de":""}"#
        );
    }

    #[test]
    fn plain_text_of_any_language_with_line_breaks_is_taken_as_it_is() {
        for text in [
            "a",
            "Example Operator\n\n1 Example Street\ncontact@example.com",
            "\u{c4}rger & <b>Spa\u{df}</b> \"quoted\" https://example.com/?a=1&b=2",
        ] {
            assert_eq!(found(&imprint(text)), [], "{text:?}");
        }
        let document = json!({
            "imprint": "a\nb",
            "abuse_email": "abuse@example.com",
            "privacy_additions_en": "c",
            "privacy_additions_de": "d",
        });
        let parsed: Legal = parse_writable(document.to_string().as_bytes()).unwrap();
        assert_eq!(serde_json::to_value(&parsed).unwrap(), document);
    }

    #[test]
    fn the_limits_count_characters() {
        let at = |field: fn(&mut Legal) -> &mut String, chars: usize| {
            let mut legal = Legal::default();
            *field(&mut legal) = "\u{e4}".repeat(chars);
            found(&legal)
        };
        let error = |pointer: &str, detail: &str| vec![(pointer.to_owned(), detail.to_owned())];
        assert_eq!(at(|legal| &mut legal.imprint, 4000), []);
        assert_eq!(
            at(|legal| &mut legal.imprint, 4001),
            error("/imprint", LONG)
        );
        assert_eq!(at(|legal| &mut legal.privacy_additions_en, 10_000), []);
        assert_eq!(
            at(|legal| &mut legal.privacy_additions_en, 10_001),
            error("/privacy_additions_en", LONG_ADDITIONS)
        );
        assert_eq!(at(|legal| &mut legal.privacy_additions_de, 10_000), []);
        assert_eq!(
            at(|legal| &mut legal.privacy_additions_de, 10_001),
            error("/privacy_additions_de", LONG_ADDITIONS)
        );
    }

    #[test]
    fn hidden_characters_and_white_space_at_the_edges_are_refused() {
        for (text, detail) in [
            (" ", EDGES),
            ("\n", EDGES),
            (" a", EDGES),
            ("a\n", EDGES),
            ("a\r\nb", HIDDEN),
            ("a\tb", HIDDEN),
            ("a\u{0}b", HIDDEN),
            ("a\u{202e}b", HIDDEN),
            ("a\u{200b}b", HIDDEN),
            ("a\u{2028}b", HIDDEN),
        ] {
            assert_eq!(
                found(&imprint(text)),
                [("/imprint".to_owned(), detail.to_owned())],
                "{text:?}"
            );
        }
    }

    #[test]
    fn every_wrong_field_is_reported() {
        let legal = Legal {
            imprint: " a".to_owned(),
            abuse_email: "nobody".to_owned(),
            privacy_additions_en: "a\tb".to_owned(),
            privacy_additions_de: "b ".to_owned(),
        };
        let wrong = Email::parse("nobody").unwrap_err().to_string();
        assert_eq!(
            found(&legal),
            [
                ("/imprint", EDGES),
                ("/abuse_email", wrong.as_str()),
                ("/privacy_additions_en", HIDDEN),
                ("/privacy_additions_de", EDGES),
            ]
            .map(|(pointer, detail)| (pointer.to_owned(), detail.to_owned()))
        );
    }

    /// The address goes into a `mailto:` link: no header, second recipient or line can be added.
    #[test]
    fn the_address_is_one_address() {
        for wrong in [
            "a@example.com,b@example.com",
            "a@example.com?subject=x",
            "a@example.com\nb",
            "mailto:a@example.com",
            "<a@example.com>",
            " ",
        ] {
            let legal = Legal {
                abuse_email: wrong.to_owned(),
                ..Legal::default()
            };
            assert_eq!(found(&legal).len(), 1, "{wrong:?}");
        }
    }
}
