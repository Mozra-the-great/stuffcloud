//! Property tests of the API building blocks (ADR 0010): entity tags and preconditions, the
//! write query string, JSON Pointers and writable documents.

use proptest::prelude::*;
use serde_json::{Value, json};
use stuffcloud_core::body::{MAX_FIELD_ERRORS, canonical, parse_writable};
use stuffcloud_core::etag::{Condition, EntityTag, MAX_TAGS};
use stuffcloud_core::field::JsonPointer;
use stuffcloud_core::legal::Legal;
use stuffcloud_core::query::{QueryError, ResourceQuery, SessionsQuery, WriteQuery};
use stuffcloud_core::settings::{Appearance, ReservedNames, SeasonChoice};
use stuffcloud_core::tool_switches::{TOOL_IDS, ToolSwitches};

/// Opaque entity tag values: the allowed characters, commas and slashes included.
fn opaque() -> impl Strategy<Value = String> {
    "[!#-~]{1,12}"
}

fn tag_list() -> impl Strategy<Value = Vec<(bool, String)>> {
    prop::collection::vec((any::<bool>(), opaque()), 1..=8)
}

fn header_of(tags: &[(bool, String)], separator: &str) -> String {
    tags.iter()
        .map(|(weak, opaque)| format!("{}\"{opaque}\"", if *weak { "W/" } else { "" }))
        .collect::<Vec<_>>()
        .join(separator)
}

proptest! {
    #[test]
    fn etag_parse_never_panics_and_round_trips(input in any::<String>()) {
        if let Ok(condition) = Condition::parse(&input) {
            let rendered = condition.to_string();
            prop_assert_eq!(Condition::parse(&rendered), Ok(condition.clone()));
            if let Condition::Tags(tags) = &condition {
                prop_assert!(!tags.is_empty() && tags.len() <= MAX_TAGS);
                for tag in tags {
                    prop_assert!(tag.opaque().chars().all(|c| c == '!' || ('#'..='~').contains(&c)));
                }
            }
        }
    }

    #[test]
    fn generated_lists_parse_to_exactly_their_tags(
        tags in tag_list(),
        separator in prop::sample::select(vec![",", ", ", " ,\t", ",,"]),
    ) {
        let header = header_of(&tags, separator);
        match Condition::parse(&header) {
            Ok(Condition::Tags(parsed)) => {
                prop_assert_eq!(parsed.len(), tags.len());
                for (tag, (weak, opaque)) in parsed.iter().zip(&tags) {
                    prop_assert_eq!(tag.is_weak(), *weak);
                    prop_assert_eq!(tag.opaque(), opaque.as_str());
                }
            }
            other => prop_assert!(false, "{header:?} gave {other:?}"),
        }
    }

    #[test]
    fn if_match_and_if_none_match_agree_for_strong_tags(tags in tag_list(), current in opaque()) {
        let current = EntityTag::strong(&current).unwrap();
        let strong_only: Vec<(bool, String)> =
            tags.iter().map(|(_, opaque)| (false, opaque.clone())).collect();
        let condition = Condition::parse(&header_of(&strong_only, ",")).unwrap();
        // With strong tags only, "some tag matches" is the same for both comparisons.
        prop_assert_eq!(
            condition.if_match(Some(&current)),
            !condition.if_none_match(Some(&current))
        );
        prop_assert!(!condition.if_match(None));
        prop_assert!(condition.if_none_match(None));
    }

    #[test]
    fn write_query_accepts_only_dry_run(input in "[a-z_=&%0-9]{0,40}") {
        match WriteQuery::parse(Some(&input)) {
            Ok(query) => {
                let pairs: Vec<&str> = input.split('&').filter(|p| !p.is_empty()).collect();
                prop_assert!(pairs.len() <= 1);
                prop_assert_eq!(query.dry_run, pairs.first() == Some(&"dry_run=true"));
            }
            Err(QueryError::TooLong) => prop_assert!(false, "short input"),
            Err(_) => {}
        }
    }

    /// Every accepted query of a resource write is a set of its two parameters, each at most once.
    #[test]
    fn resource_query_accepts_only_its_two_parameters(
        parts in prop::collection::vec(
            prop_oneof![
                prop::sample::select(vec![
                    "dry_run=true", "dry_run=false", "managed=true", "managed=false", "",
                ]).prop_map(str::to_owned),
                "[a-z_=%0-9]{0,12}",
            ],
            0..4,
        ),
    ) {
        if let Ok(query) = ResourceQuery::parse(Some(&parts.join("&"))) {
            let value = |name: &str| {
                let given: Vec<&str> = parts
                    .iter()
                    .filter_map(|part| part.strip_prefix(name)?.strip_prefix('='))
                    .collect();
                assert!(given.len() <= 1, "{given:?}");
                given.first().map(|text| *text == "true")
            };
            prop_assert_eq!(query.managed, value("managed"));
            prop_assert_eq!(query.dry_run, value("dry_run") == Some(true));
            for part in &parts {
                prop_assert!(
                    ["", "dry_run=true", "dry_run=false", "managed=true", "managed=false"].contains(&part.as_str())
                );
            }
        }
    }

    #[test]
    fn sessions_query_accepts_only_its_flags(input in "(&|revoke_tokens|end_edit_links|=true|=false|[a-z_=&%0-9]{0,3}){0,8}") {
        match SessionsQuery::parse(Some(&input)) {
            Ok(query) => {
                let pairs: Vec<&str> = input.split('&').filter(|p| !p.is_empty()).collect();
                let known = ["revoke_tokens=true", "revoke_tokens=false", "end_edit_links=true", "end_edit_links=false"];
                prop_assert!(pairs.iter().all(|pair| known.contains(pair)), "{:?}", pairs);
                prop_assert!(pairs.len() <= 2);
                prop_assert_eq!(query.revoke_tokens, pairs.contains(&"revoke_tokens=true"));
                prop_assert_eq!(query.end_edit_links, pairs.contains(&"end_edit_links=true"));
            }
            Err(QueryError::TooLong) => prop_assert!(false, "short input"),
            Err(_) => {}
        }
    }

    #[test]
    fn pointer_tokens_round_trip(segments in prop::collection::vec("[a-z~/0-9]{0,6}", 0..6)) {
        let pointer = segments
            .iter()
            .fold(JsonPointer::root(), |pointer, segment| pointer.key(segment));
        prop_assert_eq!(pointer.tokens(), Some(segments));
    }

    #[test]
    fn reserved_names_errors_point_into_the_document(
        names in prop::collection::vec("[a-zA-Z0-9_-]{0,8}", 0..20),
        extra in prop::option::of("[a-z]{1,5}"),
    ) {
        let mut document = json!({"names": names});
        if let Some(extra) = extra.as_deref().filter(|name| *name != "names" && *name != "meta") {
            document[extra] = json!(1);
        }
        match parse_writable::<ReservedNames>(document.to_string().as_bytes()) {
            Ok(parsed) => {
                // Accepted documents are canonical: they survive a round trip unchanged.
                prop_assert_eq!(parsed.names.clone(), names);
                let again: ReservedNames = parse_writable(canonical(&parsed).as_bytes()).unwrap();
                prop_assert_eq!(again, parsed);
            }
            Err(stuffcloud_core::body::BodyError::Invalid(errors)) => {
                prop_assert!(!errors.is_empty() && errors.len() <= MAX_FIELD_ERRORS);
                for error in errors {
                    let target: Option<&Value> = document.pointer(error.pointer.as_str());
                    prop_assert!(target.is_some(), "{:?} points nowhere in {document}", error.pointer);
                }
            }
            Err(other) => prop_assert!(false, "{other:?}"),
        }
    }

    /// A list of switched-off tools is accepted when every entry is a tool and none is there twice, and
    /// every other entry is named.
    #[test]
    fn tool_switches_name_every_entry_that_is_no_tool_or_repeated(
        ids in prop::collection::vec(
            prop_oneof![
                4 => prop::sample::select(TOOL_IDS.to_vec()).prop_map(str::to_owned),
                1 => "[a-z0-9-]{0,8}",
            ],
            0..12,
        ),
    ) {
        let wrong: Vec<String> = ids
            .iter()
            .enumerate()
            .filter(|(index, id)| !TOOL_IDS.contains(&id.as_str()) || ids[..*index].contains(id))
            .map(|(index, _id)| format!("/disabled/{index}"))
            .collect();
        match parse_writable::<ToolSwitches>(json!({ "disabled": ids }).to_string().as_bytes()) {
            Ok(document) => {
                prop_assert_eq!(wrong, Vec::<String>::new());
                prop_assert_eq!(document.disabled, ids);
            }
            Err(stuffcloud_core::body::BodyError::Invalid(errors)) => {
                let named: Vec<&str> = errors.iter().map(|error| error.pointer.as_str()).collect();
                prop_assert_eq!(named, wrong);
            }
            Err(other) => prop_assert!(false, "{other:?}"),
        }
    }

    /// A text of the group `legal` is accepted as it is or not at all, and an accepted one hides nothing.
    #[test]
    fn a_legal_text_is_plain_text(
        text in prop_oneof![
            any::<String>(),
            "[ a-z<>&\n\r\t\u{200b}\u{202e}]{0,12}",
        ],
    ) {
        let sent = json!({
            "imprint": text, "abuse_email": "", "privacy_additions_en": "", "privacy_additions_de": "",
        });
        let hidden = text.chars().any(|c| (c.is_control() && c != '\n') || matches!(c, '\u{200b}' | '\u{202e}'));
        match parse_writable::<Legal>(sent.to_string().as_bytes()) {
            Ok(document) => {
                prop_assert!(!hidden);
                prop_assert_eq!(document.imprint.trim(), &text);
                prop_assert_eq!(serde_json::to_value(&document).unwrap(), sent);
            }
            Err(_) => prop_assert!(
                hidden || text.trim() != text || !text.is_ascii(),
            ),
        }
    }

    #[test]
    fn appearance_accepts_exactly_the_season_choices(
        name in prop_oneof![
            "[a-zA-Z_-]{0,16}",
            prop::sample::select(SeasonChoice::ALL.iter().map(|c| c.as_str().to_owned()).collect::<Vec<_>>()),
        ],
    ) {
        let known = SeasonChoice::ALL.iter().find(|choice| choice.as_str() == name);
        let parsed = parse_writable::<Appearance>(json!({ "season": name }).to_string().as_bytes());
        match (known, parsed) {
            (Some(choice), Ok(document)) => {
                prop_assert_eq!(document.season, *choice);
                prop_assert_eq!(canonical(&document), json!({ "season": name }).to_string());
            }
            (None, Err(_)) => {}
            (known, parsed) => prop_assert!(false, "{name:?}: {known:?} vs {parsed:?}"),
        }
    }
}
