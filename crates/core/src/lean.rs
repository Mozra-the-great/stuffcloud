//! A writable document from a large body, without a tree of the whole of it.
//!
//! [`parse_writable`](crate::body::parse_writable) makes a [`serde_json::Value`] of everything that was sent, `meta` and unknown members included.
//! A body such as `{"meta":[0,0,...` takes many times its length then, which is fine for the small bodies of most routes. [`parse_lean`] reads
//! the bytes twice instead: once for the names of the members, once into the fields of the type. What nobody asked for is skipped where it is.

use std::collections::BTreeSet;
use std::fmt;

use serde::de::{
    DeserializeSeed, Deserializer, IgnoredAny, IntoDeserializer as _, MapAccess, Visitor,
};
use serde::forward_to_deserialize_any;

use crate::body::{BodyError, MAX_FIELD_ERRORS, META_FIELD, Writable, pointer_of};
use crate::field::{FieldError, FieldErrorCode, JsonPointer};
use crate::query::{clip, clip_name};

/// The most of a message that an answer shows. Some of those of `serde` repeat the value.
const MAX_DETAIL_BYTES: usize = 300;

/// The members of a document.
struct Names {
    known: BTreeSet<&'static str>,
    /// Those that the resource does not have, as many as an answer lists.
    unknown: BTreeSet<String>,
}

/// Reads the names of the members and skips what they say.
struct NamesVisitor(&'static [&'static str]);

impl<'de> Visitor<'de> for NamesVisitor {
    type Value = Names;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a JSON object")
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Names, A::Error> {
        let mut names = Names {
            known: BTreeSet::new(),
            unknown: BTreeSet::new(),
        };
        while let Some(name) = map.next_key::<String>()? {
            let _skipped: IgnoredAny = map.next_value()?;
            if let Some(&known) = self.0.iter().find(|&&known| known == name) {
                let _new = names.known.insert(known);
            } else if name != META_FIELD && names.unknown.len() < MAX_FIELD_ERRORS {
                let _new = names.unknown.insert(clip_name(&name));
            }
        }
        Ok(names)
    }
}

/// A document of which only the members `fields` are there.
struct Known<D> {
    inner: D,
    fields: &'static [&'static str],
}

impl<'de, D: Deserializer<'de>> Deserializer<'de> for Known<D> {
    type Error = D::Error;

    fn deserialize_any<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, D::Error> {
        self.inner.deserialize_map(KnownVisitor {
            visitor,
            fields: self.fields,
        })
    }

    forward_to_deserialize_any! {
        bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64 char str string bytes byte_buf option unit unit_struct newtype_struct
        seq tuple tuple_struct map struct enum identifier ignored_any
    }
}

struct KnownVisitor<V> {
    visitor: V,
    fields: &'static [&'static str],
}

impl<'de, V: Visitor<'de>> Visitor<'de> for KnownVisitor<V> {
    type Value = V::Value;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.visitor.expecting(f)
    }

    fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<V::Value, A::Error> {
        self.visitor.visit_map(KnownMembers {
            map,
            fields: self.fields,
        })
    }
}

struct KnownMembers<A> {
    map: A,
    fields: &'static [&'static str],
}

impl<'de, A: MapAccess<'de>> MapAccess<'de> for KnownMembers<A> {
    type Error = A::Error;

    fn next_key_seed<K: DeserializeSeed<'de>>(
        &mut self,
        seed: K,
    ) -> Result<Option<K::Value>, A::Error> {
        while let Some(name) = self.map.next_key::<String>()? {
            if self.fields.contains(&name.as_str()) {
                return seed.deserialize(name.into_deserializer()).map(Some);
            }
            let _skipped: IgnoredAny = self.map.next_value()?;
        }
        Ok(None)
    }

    fn next_value_seed<S: DeserializeSeed<'de>>(&mut self, seed: S) -> Result<S::Value, A::Error> {
        self.map.next_value_seed(seed)
    }
}

fn malformed(error: &serde_json::Error) -> BodyError {
    BodyError::Malformed(error.to_string())
}

/// What a document is that is no object. `first` is its first character.
fn kind_of(first: Option<char>) -> &'static str {
    match first {
        Some('n') => "null",
        Some('t' | 'f') => "a boolean",
        Some('"') => "a string",
        Some('[') => "an array",
        _ => "a number",
    }
}

/// `serde_json` says this of an array with too many elements for a structure, as if it were bad JSON. The first reading saw that it is not.
const TOO_MANY: &str = "trailing characters";
/// What the answer says of it.
const MESSAGE_TOO_MANY: &str = "expected fewer elements in array";

/// The message without the place in the text that `serde_json` adds: the pointer says where it is.
fn message(error: &serde_json::Error) -> String {
    let text = error.to_string();
    let place = format!(" at line {} column {}", error.line(), error.column());
    let text = text.strip_suffix(&place).unwrap_or(&text);
    if text == TOO_MANY {
        return MESSAGE_TOO_MANY.to_owned();
    }
    clip(text, MAX_DETAIL_BYTES)
}

/// As [`parse_writable`](crate::body::parse_writable), with the same errors, in memory of about the length of `body`. Three things differ: a
/// member that is there twice is an error, as nobody can say which one counts; messages and names are cut when they are long, and may be shorter; and `meta` may be nested
/// as deep as it likes.
///
/// # Errors
///
/// As [`parse_writable`](crate::body::parse_writable).
pub fn parse_lean<T: Writable>(body: &[u8]) -> Result<T, BodyError> {
    let text = std::str::from_utf8(body)
        .map_err(|_error| BodyError::Malformed("it is not valid UTF-8".to_owned()))?;
    let first = text
        .chars()
        .find(|char| !matches!(char, ' ' | '\t' | '\n' | '\r'));
    if first != Some('{') {
        let _checked: IgnoredAny = serde_json::from_str(text).map_err(|error| malformed(&error))?;
        return Err(BodyError::Invalid(vec![FieldError::new(
            JsonPointer::root(),
            FieldErrorCode::InvalidType,
            format!("expected a JSON object, got {}", kind_of(first)),
        )]));
    }
    let mut reader = serde_json::Deserializer::from_str(text);
    let names = reader
        .deserialize_map(NamesVisitor(T::FIELDS))
        .and_then(|names| reader.end().map(|()| names))
        .map_err(|error| malformed(&error))?;
    let root = JsonPointer::root();
    let mut errors: Vec<FieldError> = names
        .unknown
        .iter()
        .map(|name| {
            FieldError::new(
                root.key(name),
                FieldErrorCode::UnknownField,
                format!("unknown field {name:?}"),
            )
        })
        .collect();
    let missing: Vec<_> = T::FIELDS
        .iter()
        .filter(|name| !names.known.contains(*name))
        .map(|name| {
            FieldError::new(
                root.key(name),
                FieldErrorCode::MissingField,
                format!("missing field {name:?} (PUT takes the full writable shape)"),
            )
        })
        .collect();
    if missing.is_empty() {
        let mut reader = serde_json::Deserializer::from_str(text);
        let document = Known {
            inner: &mut reader,
            fields: T::FIELDS,
        };
        match serde_path_to_error::deserialize::<_, T>(document) {
            Ok(parsed) => {
                errors.extend(parsed.validate());
                if errors.is_empty() {
                    return Ok(parsed);
                }
            }
            Err(error) => {
                let detail = message(error.inner());
                // Half a character or a number that is too large: seen only by whoever reads the value.
                if !error.inner().is_data() && detail != MESSAGE_TOO_MANY {
                    return Err(malformed(error.inner()));
                }
                errors.push(FieldError::new(
                    pointer_of(error.path()),
                    FieldErrorCode::InvalidType,
                    detail,
                ));
            }
        }
    }
    errors.extend(missing);
    errors.truncate(MAX_FIELD_ERRORS);
    Err(BodyError::Invalid(errors))
}

#[cfg(test)]
#[path = "lean_tests.rs"]
mod tests;
