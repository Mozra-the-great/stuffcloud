use std::fmt::Write as _;

use proptest::prelude::*;
use serde::de::Expected;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::*;
use crate::body::{
    Action, MAX_VALUES, parse_action, parse_members, parse_writable, parse_writable_value,
};

#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Colour {
    Red,
    Blue,
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Part {
    size: u8,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    colour: Option<Colour>,
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Sample {
    name: String,
    parts: Vec<Part>,
}

impl Writable for Sample {
    const FIELDS: &'static [&'static str] = &["name", "parts"];

    fn validate(&self) -> Vec<FieldError> {
        let empty = FieldError::new(
            JsonPointer::root().key("name"),
            FieldErrorCode::InvalidValue,
            "empty",
        );
        self.name.is_empty().then_some(empty).into_iter().collect()
    }
}

/// What an action asks for: a member that may be missing, and no `meta`.
#[derive(Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
struct Act {
    name: String,
    #[serde(default)]
    parts: Vec<Part>,
}

impl Action for Act {
    const REQUIRED: &'static [&'static str] = &["name"];
    const OPTIONAL: &'static [&'static str] = &["parts"];

    fn validate(&self) -> Vec<FieldError> {
        Vec::new()
    }
}

/// Both ways to read a resource out of a body, which have to agree on one that is small.
fn lean(body: &str) -> Result<Sample, BodyError> {
    let read = parse_writable(body.as_bytes());
    assert_eq!(parse_lean(body.as_bytes()), read, "{body}");
    read
}

/// The errors of the tree of a body, without what the other way does not know: the length of a list, and what is there instead of a name.
fn without_length(mut errors: Vec<FieldError>) -> BodyError {
    for error in &mut errors {
        if error.detail.starts_with("invalid length") && error.detail.ends_with(MESSAGE_TOO_MANY) {
            MESSAGE_TOO_MANY.clone_into(&mut error.detail);
        }
        if error.detail.starts_with("invalid type") && error.detail.ends_with(MESSAGE_NO_NAME) {
            MESSAGE_NO_NAME.clone_into(&mut error.detail);
        }
    }
    BodyError::Invalid(errors)
}

fn tree(body: &str) -> Result<Value, BodyError> {
    serde_json::from_str(body).map_err(|error| malformed(&error))
}

/// What every route did before #532: a tree of the whole body, then the document.
fn other(body: &str) -> Result<Sample, BodyError> {
    parse_writable_value(tree(body)?).map_err(without_length)
}

fn other_action(body: &str) -> Result<Act, BodyError> {
    parse_members(tree(body)?, &Members::of_action::<Act>(), Act::validate).map_err(without_length)
}

/// Bodies whose answer has to be that of the tree, to the letter.
#[test]
fn the_answers_are_those_of_the_other_parser() {
    for body in [
        r#"{"name":"a","parts":[{"size":1}]}"#,
        r#" { "parts" : [] , "meta" : {"name":1,"x":[[{}]]} , "name" : "\u00e4\ud83d\ude00" } "#,
        r#"{"name":"","parts":[],"zebra":1,"ant":{}}"#,
        r#"{"parts":[],"b":1,"a":2}"#,
        r#"{"meta":1}"#,
        "{}",
        r#"{"name":1,"parts":[]}"#,
        r#"{"name":"a","parts":[{"size":1},{"size":300}],"x":0}"#,
        r#"{"name":"a","parts":[{"size":1},{}]}"#,
        r#"{"name":"a","parts":[{"size":1,"weight":2}]}"#,
        r#"{"name":"a","parts":[{"size":1,"colour":"red"},{"size":1,"colour":null}]}"#,
        r#"{"name":"a","parts":[{"size":1,"colour":"green"}]}"#,
        r#"{"name":"a","parts":[{"size":1,"colour":2}]}"#,
        r#"{"name":"a","parts":[{"size":1,"colour":["red"]}]}"#,
        r#"{"name":"a","parts":[{"size":1,"colour":{"blue":null}}]}"#,
        r#"{"name":"a","parts":[{"size":1,"colour":{"blue":1}}]}"#,
        r#"{"name":"a","parts":"b"}"#,
        r#"{"name":"a","parts":[[1],[]]}"#,
        r#"{"name":"a","parts":[[1,2]]}"#,
        r#"{"name":null,"parts":[]}"#,
        "null",
        "true",
        " false",
        "[1]",
        "-1.5",
        "\t\"text\"",
    ] {
        assert_eq!(lean(body), other(body), "{body}");
        assert_eq!(
            parse_action::<Act>(body.as_bytes()),
            other_action(body),
            "{body}"
        );
    }
}

#[test]
fn an_action_has_no_meta_and_its_optional_members_may_be_missing() {
    let read = |body: &str| parse_action::<Act>(body.as_bytes());
    assert_eq!(
        read(r#"{"name":"a"}"#),
        Ok(Act {
            name: "a".to_owned(),
            parts: Vec::new()
        })
    );
    let Err(BodyError::Invalid(errors)) = read(r#"{"meta":1}"#) else {
        panic!("accepted");
    };
    let details: Vec<_> = errors.iter().map(|error| error.detail.as_str()).collect();
    assert_eq!(
        details,
        ["unknown field \"meta\"", "missing field \"name\""]
    );
}

/// As many values as there may be, and one more. The object of a part is one, and so is the list.
#[test]
fn a_document_has_only_so_many_values() {
    // The name and the list, and two for each part.
    let parts = (MAX_VALUES - 2) / 2;
    let body = |name: &str, parts: usize, more: &str| {
        let parts = vec![r#"{"size":1}"#; parts].join(",");
        format!(r#"{{"name":{name},"parts":[{parts}]{more}}}"#)
    };
    let fits = body("\"a\"", parts, "");
    assert!(parse_writable::<Sample>(fits.as_bytes()).is_ok());
    assert!(parse_action::<Act>(fits.as_bytes()).is_ok());

    let refused = |body: &str| match parse_writable::<Sample>(body.as_bytes()) {
        Err(BodyError::Invalid(errors)) => errors,
        other => panic!("{other:?}"),
    };
    let one_more = body("[1]", parts, "");
    let error = |count: usize| {
        FieldError::new(
            JsonPointer::root().key("parts"),
            FieldErrorCode::TooMany,
            format!("the document has {count} values, at most {MAX_VALUES} are allowed"),
        )
    };
    assert_eq!(refused(&one_more), [error(MAX_VALUES + 1)]);
    assert!(matches!(
        parse_action::<Act>(one_more.as_bytes()),
        Err(BodyError::Invalid(errors)) if errors == [error(MAX_VALUES + 1)]
    ));
    // Whoever bounds its lists itself does not count.
    let many = body("\"a\"", parts + 1, "");
    assert!(parse_lean::<Sample>(many.as_bytes()).is_ok());
    // What is wrong besides is said too.
    let unknown = refused(&body("\"a\"", parts + 1, ",\"x\":1"));
    assert_eq!(unknown.len(), 2);
    assert_eq!(unknown[0].code, FieldErrorCode::UnknownField);
    assert_eq!(unknown[1], error(MAX_VALUES + 2));
    let missing = format!(r#"{{"parts":[{}]}}"#, vec!["0"; MAX_VALUES].join(","));
    let missing = refused(&missing);
    assert_eq!(missing.len(), 2);
    assert_eq!(missing[0], error(MAX_VALUES + 1));
    assert_eq!(missing[1].code, FieldErrorCode::MissingField);
}

/// What nobody reads is not counted: a `GET` may have as much `meta` as it likes.
#[test]
fn meta_does_not_count() {
    let body = |member: &str| {
        let many = vec!["0"; 2 * MAX_VALUES].join(",");
        format!(r#"{{"name":"a","parts":[],"{member}":[{many}]}}"#)
    };
    assert!(parse_writable::<Sample>(body("meta").as_bytes()).is_ok());
    let Err(BodyError::Invalid(errors)) = parse_writable::<Sample>(body("x").as_bytes()) else {
        panic!("accepted");
    };
    assert_eq!(errors.len(), 1);
    assert_eq!(errors[0].code, FieldErrorCode::UnknownField);
}

#[test]
fn every_kind_of_value_counts_once() {
    for (text, expected) in [
        ("null", 1),
        ("true", 1),
        ("-1", 1),
        ("1", 1),
        ("1.5", 1),
        ("\"a\"", 1),
        ("\"\\n\"", 1),
        ("[]", 1),
        ("{}", 1),
        ("[null,true,-1,1,1.5,\"\"]", 7),
        ("{\"a\":[[]],\"b\":{\"c\":0}}", 5),
    ] {
        let mut count = 0;
        Count(&mut count)
            .deserialize(&mut serde_json::Deserializer::from_str(text))
            .unwrap();
        assert_eq!(count, expected, "{text}");
    }
    let mut full = usize::MAX;
    Count(&mut full).deserialize(json!(1)).unwrap();
    assert_eq!(full, usize::MAX);
}

#[test]
fn what_is_no_json_is_malformed() {
    for body in [
        "",
        " ",
        "{",
        "nul",
        "[1",
        r#"{"name":"a","parts":[]"#,
        r#"{"name":"a","parts":[]} x"#,
        r#"{"name":"a","parts":[],"meta":[}"#,
        r#"{"name":"\ud800","parts":[]}"#,
        r#"{"name":"a","parts":[{"size":1e999}]}"#,
    ] {
        assert!(matches!(lean(body), Err(BodyError::Malformed(_))), "{body}");
        assert!(matches!(other(body), Err(BodyError::Malformed(_))));
    }
    assert_eq!(
        parse_lean::<Sample>(b"{\"name\":\"\xff\"}"),
        Err(BodyError::Malformed("it is not valid UTF-8".to_owned()))
    );
}

#[test]
fn a_member_that_is_there_twice_is_an_error() {
    let Err(BodyError::Invalid(errors)) = lean(r#"{"name":"a","name":"b","parts":[]}"#) else {
        panic!("accepted");
    };
    assert_eq!(errors.len(), 1);
    assert_eq!(errors[0].detail, "duplicate field `name`");
}

#[test]
fn meta_may_be_deep() {
    let deep = format!("{}{}", "[".repeat(5000), "]".repeat(5000));
    let body = format!(r#"{{"name":"a","parts":[],"meta":{deep}}}"#);
    assert!(lean(&body).is_ok());
}

/// Nobody reads these values, so nobody sees that they cannot be read. Where somebody does, they are bad JSON.
#[test]
fn what_is_skipped_is_checked_for_its_grammar_alone() {
    for value in [r#""\ud800""#, "1e999", r#"[{"a":"\udc00x"},-1e999]"#] {
        let body = format!(r#"{{"name":"a","parts":[],"meta":{value}}}"#);
        assert!(lean(&body).is_ok(), "{value}");
        assert!(matches!(other(&body), Err(BodyError::Malformed(_))));
        let body = format!(r#"{{"name":{value},"parts":[]}}"#);
        assert!(matches!(
            parse_writable::<Sample>(body.as_bytes()),
            Err(BodyError::Malformed(_))
        ));
    }
    for broken in [r#""\x""#, "01", r#""\ud8""#] {
        let body = format!(r#"{{"name":"a","parts":[],"meta":{broken}}}"#);
        assert!(
            matches!(lean(&body), Err(BodyError::Malformed(_))),
            "{broken}"
        );
    }
}

/// An answer does not repeat a body.
#[test]
fn errors_are_short_however_long_the_body_is() {
    let long = "x".repeat(100_000);
    for body in [
        format!(r#"{{"name":"a","parts":"{long}"}}"#),
        format!(r#"{{"name":"a","parts":[],"{long}":1}}"#),
        format!(r#"{{"name":"a","parts":[{{"{long}":1}}]}}"#),
    ] {
        let Err(BodyError::Invalid(errors)) = lean(&body) else {
            panic!("accepted");
        };
        assert_eq!(errors.len(), 1);
        assert!(errors[0].detail.len() < 400, "{}", errors[0].detail.len());
        assert!(errors[0].pointer.as_str().len() < 400);
    }
    // From the last name to the first, so the one after the last that is kept would come first in the answer.
    let mut many = String::new();
    for name in (0..=MAX_FIELD_ERRORS).rev() {
        write!(many, ",\"{name:03}\":1").unwrap();
    }
    let Err(BodyError::Invalid(errors)) = lean(&format!(r#"{{"name":"a","parts":[]{many}}}"#))
    else {
        panic!("accepted");
    };
    assert_eq!(errors.len(), MAX_FIELD_ERRORS);
    assert_eq!(errors[0].pointer.as_str(), "/001");
}

/// A pointer has a name that is as long as it may be, and stops before a longer one.
#[test]
fn a_pointer_stops_before_a_very_long_name() {
    for (length, expected) in [
        (200, format!("/parts/0/{}", "x".repeat(200))),
        (201, "/parts/0".to_owned()),
    ] {
        let name = "x".repeat(length);
        let body = format!(r#"{{"name":"a","parts":[{{"{name}":1}}]}}"#);
        let Err(BodyError::Invalid(errors)) = lean(&body) else {
            panic!("accepted");
        };
        assert_eq!(errors[0].pointer.as_str(), expected);
    }
}

#[test]
fn the_visitors_say_what_they_expect() {
    let count: &dyn Expected = &Count(&mut 0);
    assert_eq!(count.to_string(), "a value");
    let rules = Members::of_writable::<Sample>();
    let names = NamesVisitor {
        rules: &rules,
        count: false,
    };
    let expected: &dyn Expected = &names;
    assert_eq!(expected.to_string(), "a JSON object");
    let known = KnownVisitor {
        visitor: names,
        rules: &rules,
    };
    let expected: &dyn Expected = &known;
    assert_eq!(expected.to_string(), "a JSON object");
}

fn value() -> impl Strategy<Value = Value> {
    let leaf = prop_oneof![
        Just(Value::Null),
        any::<bool>().prop_map(Value::from),
        (0..400_i64).prop_map(Value::from),
        "[a-c\u{e4}\"]{0,3}".prop_map(Value::from),
        "red|blue".prop_map(Value::from),
    ];
    leaf.prop_recursive(4, 24, 4, |inner| {
        prop_oneof![
            prop::collection::vec(inner.clone(), 0..4).prop_map(Value::from),
            prop::collection::vec(("name|parts|size|colour|red|meta|x", inner), 0..4)
                .prop_map(|members| Value::Object(members.into_iter().collect())),
        ]
    })
}

/// Compares the answer for a body with that of its tree. An object with several members is no colour, and only the tree says that; the other
/// way says what is wrong with the first of them.
fn agree<T: fmt::Debug + PartialEq>(
    read: &Result<T, BodyError>,
    mut tree: Result<T, BodyError>,
) -> Result<(), TestCaseError> {
    if let (Err(BodyError::Invalid(read)), Err(BodyError::Invalid(tree))) = (read, &mut tree) {
        for (error, other) in read.iter().zip(tree) {
            if other.detail.ends_with("expected map with a single key") {
                error.detail.clone_into(&mut other.detail);
            }
        }
    }
    prop_assert_eq!(read, &tree);
    Ok(())
}

proptest! {
    /// Whatever is sent: the same document or the same errors.
    #[test]
    fn both_parsers_agree(
        name in value(), parts in value(), more in value(), shape in 0..5_u8,
    ) {
        let document = match shape {
            0 => more,
            1 => json!({"name": name, "parts": parts}),
            2 => json!({"name": "a", "parts": parts, "meta": more}),
            3 => json!({"name": "a", "parts": [parts, {"size": 1}], "x": more}),
            _ => json!({"name": name, "parts": [], "meta": more, "x": 1}),
        };
        let body = document.to_string();
        agree(&lean(&body), other(&body))?;
        agree(&parse_action::<Act>(body.as_bytes()), other_action(&body))?;
    }
}
