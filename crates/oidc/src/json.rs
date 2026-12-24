//! JSON as a provider has to write it: one document, and no object with the same name twice. Readers
//! disagree about which of two values counts, so a document that has both says two things.

use std::fmt;

use serde::de::{Error, MapAccess, SeqAccess, Visitor};
use serde::{Deserialize, Deserializer};
use serde_json::{Map, Value};

/// A JSON value without a repeated name at any depth.
struct Strict(Value);

struct StrictVisitor;

impl<'de> Visitor<'de> for StrictVisitor {
    type Value = Strict;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("JSON without a repeated name")
    }

    fn visit_unit<E>(self) -> Result<Strict, E> {
        Ok(Strict(Value::Null))
    }

    fn visit_bool<E>(self, value: bool) -> Result<Strict, E> {
        Ok(Strict(value.into()))
    }

    fn visit_i64<E>(self, value: i64) -> Result<Strict, E> {
        Ok(Strict(value.into()))
    }

    fn visit_u64<E>(self, value: u64) -> Result<Strict, E> {
        Ok(Strict(value.into()))
    }

    fn visit_f64<E>(self, value: f64) -> Result<Strict, E> {
        Ok(Strict(value.into()))
    }

    fn visit_str<E>(self, value: &str) -> Result<Strict, E> {
        Ok(Strict(value.into()))
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut entries: A) -> Result<Strict, A::Error> {
        let mut list = Vec::new();
        while let Some(Strict(entry)) = entries.next_element()? {
            list.push(entry);
        }
        Ok(Strict(Value::Array(list)))
    }

    fn visit_map<A: MapAccess<'de>>(self, mut members: A) -> Result<Strict, A::Error> {
        let mut map = Map::new();
        while let Some((name, Strict(value))) = members.next_entry::<String, Strict>()? {
            if map.insert(name, value).is_some() {
                return Err(A::Error::custom("a repeated name"));
            }
        }
        Ok(Strict(Value::Object(map)))
    }
}

impl<'de> Deserialize<'de> for Strict {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_any(StrictVisitor)
    }
}

/// The object that is all of `bytes`, or `None`.
pub(crate) fn object(bytes: &[u8]) -> Option<Map<String, Value>> {
    match serde_json::from_slice(bytes) {
        Ok(Strict(Value::Object(members))) => Some(members),
        _ => None,
    }
}

/// The text of a member.
pub(crate) fn text<'a>(members: &'a Map<String, Value>, name: &str) -> Option<&'a str> {
    members.get(name).and_then(Value::as_str)
}

/// Whether the list at `name` has the text `wanted`; `None` when there is no such list.
pub(crate) fn lists(members: &Map<String, Value>, name: &str, wanted: &str) -> Option<bool> {
    let list = members.get(name)?.as_array()?;
    Some(list.iter().any(|entry| entry.as_str() == Some(wanted)))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn an_object_reads_as_it_is() {
        let document = json!({
            "null": null, "yes": true, "minus": -1, "big": u64::MAX, "half": 0.5,
            "text": "a\"b", "list": [1, [], {"a": {}}], "nested": {"a": 1, "b": {"a": 2}}
        });
        assert_eq!(
            object(document.to_string().as_bytes()).map(Value::Object),
            Some(document)
        );
    }

    #[test]
    fn anything_else_is_refused() {
        for bad in [
            "",
            "[]",
            "1",
            "null",
            "{",
            "{} {}",
            r#"{"a":1,"a":1}"#,
            r#"{"a":1,"\u0061":2}"#,
            r#"{"b":{"a":1,"a":2}}"#,
            r#"{"b":[{"a":1,"a":2}]}"#,
        ] {
            assert_eq!(object(bad.as_bytes()), None, "{bad}");
        }
        assert_eq!(object(b"{\"a\":\"\xff\"}"), None);
        // Nested deeper than the parser goes: refused, no overflow.
        let deep = format!("{{\"a\":{}1{}}}", "[".repeat(5000), "]".repeat(5000));
        assert_eq!(object(deep.as_bytes()), None);
    }

    /// JSON has no bytes; another format gets a sentence.
    #[test]
    fn a_value_that_is_not_json_is_named() {
        let bytes = serde::de::value::BytesDeserializer::<serde::de::value::Error>::new(b"a");
        let error = Strict::deserialize(bytes)
            .err()
            .map(|error| error.to_string());
        assert_eq!(
            error.as_deref(),
            Some("invalid type: byte array, expected JSON without a repeated name")
        );
    }

    #[test]
    fn members_by_type() {
        let members = object(br#"{"a":"b","n":1,"l":["x",1],"s":"x"}"#).unwrap();
        assert_eq!(text(&members, "a"), Some("b"));
        assert_eq!(text(&members, "n"), None);
        assert_eq!(text(&members, "z"), None);
        assert_eq!(lists(&members, "l", "x"), Some(true));
        assert_eq!(lists(&members, "l", "y"), Some(false));
        assert_eq!(lists(&members, "s", "x"), None);
        assert_eq!(lists(&members, "z", "x"), None);
    }
}
