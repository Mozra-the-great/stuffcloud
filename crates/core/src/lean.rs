//! Documents from the bytes of a body, without a tree of what is in it (#51, #532).
//!
//! A [`serde_json::Value`] of a body such as `{"meta":[{"":0},...` takes about a hundred times its length. Every body that a client sends is
//! read here instead, twice: once for the names of the members, once into the fields of the type. What nobody asked for is skipped where it
//! is, and what is asked for is counted before it is built. Only what is a value of the type exists in memory.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use serde::de::{
    DeserializeOwned, DeserializeSeed, Deserializer, IgnoredAny, IntoDeserializer as _, MapAccess,
    SeqAccess, Visitor,
};
use serde::forward_to_deserialize_any;

use crate::body::{BodyError, MAX_FIELD_ERRORS, META_FIELD, Members, Writable, pointer_of};
use crate::field::{FieldError, FieldErrorCode, JsonPointer};
use crate::query::{clip, clip_name};

/// The most of a message that an answer shows. Some of those of `serde` repeat the value.
const MAX_DETAIL_BYTES: usize = 300;

/// Counts the values of a part of a document and keeps none of them.
struct Count<'a>(&'a mut usize);

impl Count<'_> {
    #[expect(
        clippy::unnecessary_wraps,
        reason = "the answer of every method of the visitor"
    )]
    const fn one<E>(self) -> Result<(), E> {
        *self.0 = self.0.saturating_add(1);
        Ok(())
    }
}

impl<'de> DeserializeSeed<'de> for Count<'_> {
    type Value = ();

    fn deserialize<D: Deserializer<'de>>(self, value: D) -> Result<(), D::Error> {
        value.deserialize_any(self)
    }
}

impl<'de> Visitor<'de> for Count<'_> {
    type Value = ();

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a value")
    }

    fn visit_unit<E>(self) -> Result<(), E> {
        self.one()
    }

    fn visit_bool<E>(self, _value: bool) -> Result<(), E> {
        self.one()
    }

    fn visit_i64<E>(self, _value: i64) -> Result<(), E> {
        self.one()
    }

    fn visit_u64<E>(self, _value: u64) -> Result<(), E> {
        self.one()
    }

    fn visit_f64<E>(self, _value: f64) -> Result<(), E> {
        self.one()
    }

    fn visit_str<E>(self, _value: &str) -> Result<(), E> {
        self.one()
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut list: A) -> Result<(), A::Error> {
        while list.next_element_seed(Count(self.0))?.is_some() {}
        self.one()
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<(), A::Error> {
        while map.next_key::<IgnoredAny>()?.is_some() {
            map.next_value_seed(Count(self.0))?;
        }
        self.one()
    }
}

/// The members of a document.
struct Names {
    /// Those that are read, with the number of values in each; 0 when they are not counted.
    known: BTreeMap<&'static str, usize>,
    /// Those that nobody asked for, as many as an answer lists.
    unknown: BTreeSet<String>,
}

/// Reads the names of the members and skips what they say.
struct NamesVisitor<'a> {
    rules: &'a Members,
    count: bool,
}

impl<'de> Visitor<'de> for NamesVisitor<'_> {
    type Value = Names;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a JSON object")
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Names, A::Error> {
        let mut names = Names {
            known: BTreeMap::new(),
            unknown: BTreeSet::new(),
        };
        while let Some(name) = map.next_key::<String>()? {
            if let Some(known) = self.rules.find(&name) {
                let values = names.known.entry(known).or_default();
                if self.count {
                    map.next_value_seed(Count(values))?;
                    continue;
                }
            } else if !(self.rules.ignore_meta && name == META_FIELD)
                && names.unknown.len() < MAX_FIELD_ERRORS
            {
                let _new = names.unknown.insert(clip_name(&name));
            }
            let _skipped: IgnoredAny = map.next_value()?;
        }
        Ok(names)
    }
}

/// A document of which only the members that `rules` know are there.
struct Known<'a, D> {
    inner: D,
    rules: &'a Members,
}

impl<'de, D: Deserializer<'de>> Deserializer<'de> for Known<'_, D> {
    type Error = D::Error;

    fn deserialize_any<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, D::Error> {
        self.inner.deserialize_map(KnownVisitor {
            visitor,
            rules: self.rules,
        })
    }

    forward_to_deserialize_any! {
        bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64 char str string bytes byte_buf option unit unit_struct newtype_struct
        seq tuple tuple_struct map struct enum identifier ignored_any
    }
}

struct KnownVisitor<'a, V> {
    visitor: V,
    rules: &'a Members,
}

impl<'de, V: Visitor<'de>> Visitor<'de> for KnownVisitor<'_, V> {
    type Value = V::Value;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.visitor.expecting(f)
    }

    fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<V::Value, A::Error> {
        self.visitor.visit_map(KnownMembers {
            map,
            rules: self.rules,
        })
    }
}

struct KnownMembers<'a, A> {
    map: A,
    rules: &'a Members,
}

impl<'de, A: MapAccess<'de>> MapAccess<'de> for KnownMembers<'_, A> {
    type Error = A::Error;

    fn next_key_seed<K: DeserializeSeed<'de>>(
        &mut self,
        seed: K,
    ) -> Result<Option<K::Value>, A::Error> {
        while let Some(name) = self.map.next_key::<String>()? {
            if self.rules.find(&name).is_some() {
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

/// `serde_json` says this of a value that is neither a text nor an object, where one name out of a few has to be. That is no bad JSON
/// either.
const NO_NAME: &str = "expected value";
/// What the answer says of it.
const MESSAGE_NO_NAME: &str = "expected string or map";

/// The message without the place in the text that `serde_json` adds: the pointer says where it is.
fn message(error: &serde_json::Error) -> String {
    let text = error.to_string();
    let place = format!(" at line {} column {}", error.line(), error.column());
    let text = text.strip_suffix(&place).unwrap_or(&text);
    match text {
        TOO_MANY => MESSAGE_TOO_MANY.to_owned(),
        NO_NAME => MESSAGE_NO_NAME.to_owned(),
        text => clip(text, MAX_DETAIL_BYTES),
    }
}

/// As [`parse_writable`](crate::body::parse_writable), without a limit for the number of values: for a type that bounds its lists itself,
/// such as the text of a site, whose body is far larger than others.
///
/// # Errors
///
/// As [`parse_writable`](crate::body::parse_writable).
pub fn parse_lean<T: Writable>(body: &[u8]) -> Result<T, BodyError> {
    read_document(body, &Members::of_writable::<T>(), None, T::validate)
}

/// An error for a document with more than `most` values, at the member that has the most of them.
fn too_many_values(names: &Names, most: usize) -> Option<FieldError> {
    let count = names
        .known
        .values()
        .fold(0, |sum: usize, values| sum.saturating_add(*values));
    let (largest, _values) = names.known.iter().max_by_key(|(_name, values)| **values)?;
    (count > most).then(|| {
        FieldError::new(
            JsonPointer::root().key(largest),
            FieldErrorCode::TooMany,
            format!("the document has {count} values, at most {most} are allowed"),
        )
    })
}

/// Reads a document out of a body: the errors are those of [`parse_members`](crate::body::parse_members) for the tree of the body, and the
/// memory is about the length of the body and what `most` values take, but for the message about a long text of a wrong type, which `serde`
/// escapes before it is cut (24 times its length at worst). These things differ from it: a member that is there twice is an
/// error, as nobody can say which one counts (but the last one counts within a [`SecretField`](crate::secret::SecretField)); more than `most` values are one; messages and names are cut when they are long, and may be
/// shorter; and what is skipped, such as `meta`, may be nested as deep as it likes, and only its grammar is checked: half
/// a character such as `"\ud800"` and a number that is too large, such as `1e999`, are accepted there.
///
/// # Errors
///
/// [`BodyError::Malformed`] when the bytes are not JSON, [`BodyError::Invalid`] with every field problem otherwise.
pub(crate) fn read_document<T: DeserializeOwned>(
    body: &[u8],
    rules: &Members,
    most: Option<usize>,
    validate: impl FnOnce(&T) -> Vec<FieldError>,
) -> Result<T, BodyError> {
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
        .deserialize_map(NamesVisitor {
            rules,
            count: most.is_some(),
        })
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
    let missing: Vec<_> = rules
        .required
        .iter()
        .filter(|name| !names.known.contains_key(**name))
        .map(|name| {
            FieldError::new(
                root.key(name),
                FieldErrorCode::MissingField,
                format!("missing field {name:?}{}", rules.missing_hint),
            )
        })
        .collect();
    if let Some(error) = most.and_then(|most| too_many_values(&names, most)) {
        errors.push(error);
    } else if missing.is_empty() {
        let mut reader = serde_json::Deserializer::from_str(text);
        let document = Known {
            inner: &mut reader,
            rules,
        };
        match serde_path_to_error::deserialize::<_, T>(document) {
            Ok(parsed) => {
                errors.extend(validate(&parsed));
                if errors.is_empty() {
                    return Ok(parsed);
                }
            }
            Err(error) => {
                let detail = message(error.inner());
                // Half a character or a number that is too large: seen only by whoever reads the value.
                let about_a_value = [MESSAGE_TOO_MANY, MESSAGE_NO_NAME].contains(&detail.as_str());
                if !error.inner().is_data() && !about_a_value {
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
