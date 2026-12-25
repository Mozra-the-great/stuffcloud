use std::fmt::Write as _;

use proptest::prelude::*;
use serde::de::Expected;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::*;
use crate::body::parse_writable;

#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Part {
    size: u8,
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

fn lean(body: &str) -> Result<Sample, BodyError> {
    parse_lean(body.as_bytes())
}

/// The other parser, without the one number that this one does not know.
fn other(body: &str) -> Result<Sample, BodyError> {
    parse_writable(body.as_bytes()).map_err(|mut error| {
        if let BodyError::Invalid(errors) = &mut error {
            for error in errors {
                if error.detail.starts_with("invalid length")
                    && error.detail.ends_with(MESSAGE_TOO_MANY)
                {
                    MESSAGE_TOO_MANY.clone_into(&mut error.detail);
                }
            }
        }
        error
    })
}

/// Bodies whose answer has to be that of `parse_writable`, to the letter.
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
        r#"{"name":"a","parts":[{"size":1,"colour":2}]}"#,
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
    }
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
        assert!(matches!(
            parse_writable::<Sample>(body.as_bytes()),
            Err(BodyError::Malformed(_))
        ));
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
    let names = NamesVisitor(&[]);
    let expected: &dyn Expected = &names;
    assert_eq!(expected.to_string(), "a JSON object");
    let known = KnownVisitor {
        visitor: names,
        fields: &[],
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
    ];
    leaf.prop_recursive(4, 24, 4, |inner| {
        prop_oneof![
            prop::collection::vec(inner.clone(), 0..4).prop_map(Value::from),
            prop::collection::vec(("name|parts|size|meta|x", inner), 0..4)
                .prop_map(|members| Value::Object(members.into_iter().collect())),
        ]
    })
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
        prop_assert_eq!(lean(&body), other(&body));
    }
}
