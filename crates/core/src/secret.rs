//! Secrets in settings documents (ADR 0010 decision 4 and its addendum "write-only secrets", #152).
//!
//! A settings field that holds a secret (the SMTP password, the OIDC client secret) is a
//! [`SecretField`], a tagged object with exactly one member:
//!
//! - `{"ref": "STUFFCLOUD_SECRET_SMTP"}`: the secret is a variable of the deployment
//!   configuration ([`SecretRef`]);
//! - `{"value": "..."}`: write-only: store this value. It exists only in a request;
//! - `{"stored": true}`: keep the value that is stored. It is what a read returns for one, so a
//!   document that was read can be written back unchanged.
//!
//! The value is a [`Secret`]: it prints as `[redacted]`, does not serialise, is overwritten when it
//! is dropped, and cannot be copied by accident (no `Clone`). A field that holds a value
//! serialises as `{"stored": true}`, which is exactly what is stored next to the ciphertext, so
//! no canonical form, diff or answer made from a document can hold the value.
//!
//! What a client wrote in a secret field is never repeated in an error: every message here is a
//! fixed sentence.
//!
//! A resource names its secret fields in [`Writable::SECRETS`]; the store and the API treat them
//! the same for every resource. The encryption is in [`crate::keyring`].

use std::fmt;

use serde::ser::SerializeMap;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::Value;
use zeroize::Zeroizing;

use crate::body::Writable;
use crate::field::{FieldError, FieldErrorCode, JsonPointer};
use crate::oidc::Oidc;
use crate::smtp::Smtp;
use crate::token::constant_time_eq;

/// The prefix every secret reference must have (ADR 0010 addendum, decision 4).
pub const SECRET_PREFIX: &str = "STUFFCLOUD_SECRET_";

/// The suffix of the file form of a variable; a reference names the variable without it.
pub const FILE_SUFFIX: &str = "_FILE";

/// Longest secret reference in bytes, prefix included.
pub const MAX_SECRET_REF_LEN: usize = 64;

/// Longest secret value in bytes.
pub const MAX_SECRET_LEN: usize = 1024;

/// What a secret prints as.
pub const REDACTED: &str = "[redacted]";

/// The message of every document that is not a secret field. It is a fixed text: what a client
/// wrote in a field that holds a secret is never echoed in an error, which the derived
/// `Deserialize` would do for a wrong type.
pub const SECRET_SHAPE_MESSAGE: &str = "a secret is an object with exactly one member: \"ref\" (the name of a deployment variable), \"value\" (write-only text) or \"stored\": true (keep the stored value)";

/// The message of a value that is not 1 to [`MAX_SECRET_LEN`] bytes without control characters.
pub const SECRET_VALUE_MESSAGE: &str =
    "a secret value has 1 to 1024 bytes and no control character (such as a line break)";

/// The message of a `{"stored": true}` with nothing stored.
pub const NOTHING_STORED_MESSAGE: &str =
    "no secret is stored for this field: send a \"value\" or a \"ref\"";

/// The message of a secret value in a declarative configuration file.
pub const DECLARATIVE_MESSAGE: &str = "a configuration file holds no secret value: use a \"ref\", or set the value through the API and write \"stored\": true";

/// A secret value in memory. See the module documentation for what it cannot do.
pub struct Secret(Zeroizing<String>);

impl Secret {
    /// Takes a text over without copying it.
    #[must_use]
    pub fn new(text: String) -> Self {
        Self(Zeroizing::new(text))
    }

    /// The value, only where it is used.
    #[must_use]
    pub fn expose(&self) -> &str {
        &self.0
    }

    /// Whether the value can be stored: 1 to [`MAX_SECRET_LEN`] bytes, no control character (no
    /// server takes a password with one, and a line break is usually the end of a pasted line or
    /// file).
    #[must_use]
    pub fn is_storable(&self) -> bool {
        (1..=MAX_SECRET_LEN).contains(&self.0.len()) && !self.0.chars().any(char::is_control)
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(REDACTED)
    }
}

impl fmt::Display for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(REDACTED)
    }
}

/// Compares without telling where two values of the same length differ.
impl PartialEq for Secret {
    fn eq(&self, other: &Self) -> bool {
        constant_time_eq(self.0.as_bytes(), other.0.as_bytes())
    }
}

impl Eq for Secret {}

/// A reference to a secret of the deployment configuration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SecretRef {
    /// The name of the variable (without `_FILE`): `STUFFCLOUD_SECRET_` and then capital
    /// letters, digits and `_`. The app reads the variable, or the file named by the variable
    /// with `_FILE` appended.
    pub name: String,
}

/// Why a text is not a valid secret reference.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum SecretRefError {
    /// Does not start with [`SECRET_PREFIX`].
    Prefix,
    /// Longer than [`MAX_SECRET_REF_LEN`] bytes.
    Length,
    /// Nothing after the prefix, a character other than `A-Z`, `0-9` and `_`, or the `_FILE`
    /// suffix (the file form is found by itself).
    Name,
}

impl fmt::Display for SecretRefError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Prefix => write!(f, "a secret reference must start with {SECRET_PREFIX}"),
            Self::Length => write!(
                f,
                "a secret reference has at most {MAX_SECRET_REF_LEN} characters"
            ),
            Self::Name => write!(
                f,
                "after {SECRET_PREFIX} a secret reference has capital letters, digits and '_' only, at least one, and does not end in {FILE_SUFFIX} (the file form is found by itself)"
            ),
        }
    }
}

impl std::error::Error for SecretRefError {}

impl SecretRef {
    /// Checks the name: the prefix, the length, the characters.
    ///
    /// # Errors
    ///
    /// The first rule the name breaks.
    pub fn check(&self) -> Result<(), SecretRefError> {
        let Some(rest) = self.name.strip_prefix(SECRET_PREFIX) else {
            return Err(SecretRefError::Prefix);
        };
        if self.name.len() > MAX_SECRET_REF_LEN {
            return Err(SecretRefError::Length);
        }
        if rest.is_empty()
            || !rest
                .bytes()
                .all(|byte| byte.is_ascii_uppercase() || byte.is_ascii_digit() || byte == b'_')
            || self.name.ends_with(FILE_SUFFIX)
        {
            return Err(SecretRefError::Name);
        }
        Ok(())
    }

    /// The name of the variable that holds the path of a file with the secret.
    #[must_use]
    pub fn file_variable(&self) -> String {
        format!("{}{FILE_SUFFIX}", self.name)
    }
}

/// A secret field of a settings document (see the module documentation).
#[derive(Debug, PartialEq, Eq)]
pub enum SecretField {
    /// `{"ref": "..."}`: a variable of the deployment configuration.
    Ref(SecretRef),
    /// `{"value": "..."}`: store this value (a request only).
    Value(Secret),
    /// `{"stored": true}`: the stored value.
    Stored,
}

impl SecretField {
    /// The problem of the field at `at`, if it has one: a bad reference or a value that cannot be
    /// stored.
    #[must_use]
    pub fn check(&self, at: &JsonPointer) -> Option<FieldError> {
        let (member, detail) = match self {
            Self::Ref(reference) => ("ref", reference.check().err()?.to_string()),
            Self::Value(secret) if !secret.is_storable() => {
                ("value", SECRET_VALUE_MESSAGE.to_owned())
            }
            Self::Value(_) | Self::Stored => return None,
        };
        Some(FieldError::new(
            at.key(member),
            FieldErrorCode::InvalidValue,
            detail,
        ))
    }
}

/// A value serialises as `{"stored": true}`: the form in which it is stored and read.
impl Serialize for SecretField {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(Some(1))?;
        match self {
            Self::Ref(reference) => map.serialize_entry("ref", &reference.name)?,
            Self::Value(_) | Self::Stored => map.serialize_entry("stored", &true)?,
        }
        map.end()
    }
}

impl<'de> Deserialize<'de> for SecretField {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let shape = || serde::de::Error::custom(SECRET_SHAPE_MESSAGE);
        let Value::Object(members) = Value::deserialize(deserializer)? else {
            return Err(shape());
        };
        let mut members = members.into_iter();
        let (Some((name, value)), None) = (members.next(), members.next()) else {
            return Err(shape());
        };
        match (name.as_str(), value) {
            ("ref", Value::String(name)) => Ok(Self::Ref(SecretRef { name })),
            ("value", Value::String(text)) => Ok(Self::Value(Secret::new(text))),
            ("stored", Value::Bool(true)) => Ok(Self::Stored),
            _ => Err(shape()),
        }
    }
}

/// What may be shown of a secret field that was read from the store: `null`, `{"stored": true}` or a valid
/// reference. The app stores nothing else; a document that was changed outside it may hold the value
/// itself, and anything else shows as [`REDACTED`].
#[must_use]
pub fn shown(stored: &Value) -> Value {
    let nothing_secret = match SecretField::deserialize(stored) {
        Ok(SecretField::Ref(reference)) => reference.check().is_ok(),
        Ok(SecretField::Stored) => true,
        Ok(SecretField::Value(_)) => false,
        Err(_no_secret_field) => stored.is_null(),
    };
    if nothing_secret {
        stored.clone()
    } else {
        Value::String(REDACTED.to_owned())
    }
}

/// One secret field of a resource.
#[derive(Debug, Clone, Copy)]
pub struct SecretSlot<T> {
    /// The name of the field.
    pub field: &'static str,
    /// Reads the field.
    pub get: fn(&T) -> Option<&SecretField>,
    /// The fields that say to whom the secret is presented and how (the SMTP host, port and
    /// security). A write that keeps a stored secret but changes one of them is refused: whoever may
    /// write the settings but cannot read the secret could otherwise have it sent to a server of their
    /// choice. Their values are authenticated with the ciphertext too ([`bound_values`]), so a change
    /// in the database makes the secret unusable. [`binding_of`] must know the field.
    pub binding: &'static [&'static str],
}

/// The value of each field of `binding` in the body of a resource; `None` when the body has no such
/// field or does not read. The one place that reads what a secret is bound to, for the rule of a write
/// ([`changed_binding`]) and for what is authenticated ([`bound_values`]).
fn values_of(body: &str, binding: &[&'static str]) -> Vec<(&'static str, Option<Value>)> {
    let body = serde_json::from_str::<Value>(body).ok();
    binding
        .iter()
        .map(|field| {
            let value = body.as_ref().and_then(|body| body.get(field));
            (*field, value.cloned())
        })
        .collect()
}

/// The fields of `binding` whose value differs between two bodies of a resource. A body that does
/// not read counts as different in every field.
#[must_use]
pub fn changed_binding(before: &str, after: &str, binding: &[&'static str]) -> Vec<&'static str> {
    values_of(before, binding)
        .into_iter()
        .zip(values_of(after, binding))
        .filter(|((_, old), (_, new))| old.is_none() || old != new)
        .map(|((field, _), _)| field)
        .collect()
}

/// The values of the fields `binding` in the body of a resource as one text, which is authenticated
/// with the secret ([`crate::keyring::Place::bound`]): compact JSON, a list with `[name, value]` for
/// each field in the order of `binding`, or `[name]` when the body has none. Two texts are the same
/// exactly when the names and the values are.
#[must_use]
pub fn bound_values(body: &str, binding: &[&'static str]) -> String {
    let list = values_of(body, binding)
        .into_iter()
        .map(|(field, value)| {
            let name = Value::String(field.to_owned());
            Value::Array(std::iter::once(name).chain(value).collect())
        })
        .collect();
    Value::Array(list).to_string()
}

/// The fields a stored secret is bound to ([`SecretSlot::binding`]), by where it is stored: for code
/// that has the row and not the type of its resource. Empty for a field it does not know; a bound
/// field that is missing here never opens, because it was encrypted with its own binding.
#[must_use]
pub fn binding_of(kind: &str, key: &str, field: &str) -> &'static [&'static str] {
    match (kind, key) {
        ("settings", Smtp::GROUP) => binding_in::<Smtp>(field),
        ("settings", Oidc::GROUP) => binding_in::<Oidc>(field),
        _ => &[],
    }
}

/// The binding of the secret field `field` of the resource type `T`.
fn binding_in<T: Writable>(field: &str) -> &'static [&'static str] {
    T::SECRETS
        .iter()
        .find(|slot| slot.field == field)
        .map_or(&[], |slot| slot.binding)
}

/// The problem of a field that claims a stored secret while there is none.
#[must_use]
pub fn nothing_stored(field: &str) -> FieldError {
    FieldError::new(
        JsonPointer::root().key(field).key("stored"),
        FieldErrorCode::InvalidValue,
        NOTHING_STORED_MESSAGE,
    )
}

/// The secret values in a document, each as a problem: a declarative configuration file (the
/// bootstrap file, `plan` and `apply`) never holds one.
#[must_use]
pub fn values_in<T: Writable>(document: &T) -> Vec<FieldError> {
    T::SECRETS
        .iter()
        .filter(|slot| matches!((slot.get)(document), Some(SecretField::Value(_))))
        .map(|slot| {
            FieldError::new(
                JsonPointer::root().key(slot.field).key("value"),
                FieldErrorCode::InvalidValue,
                DECLARATIVE_MESSAGE,
            )
        })
        .collect()
}

/// The fields of a document that claim a stored secret, each as [`nothing_stored`]: for a
/// document written where nothing can be stored yet (the bootstrap).
#[must_use]
pub fn stored_in<T: Writable>(document: &T) -> Vec<FieldError> {
    T::SECRETS
        .iter()
        .filter(|slot| matches!((slot.get)(document), Some(SecretField::Stored)))
        .map(|slot| nothing_stored(slot.field))
        .collect()
}

#[cfg(feature = "openapi")]
mod schema {
    use std::borrow::Cow;

    use utoipa::openapi::schema::SchemaFormat;
    use utoipa::openapi::{ObjectBuilder, OneOfBuilder, RefOr, Schema, Type};
    use utoipa::{PartialSchema, ToSchema};

    use super::SecretField;

    /// An object with the one required member `name`.
    fn form(name: &str, member: ObjectBuilder, description: &str) -> ObjectBuilder {
        ObjectBuilder::new()
            .property(name, member)
            .required(name)
            .description(Some(description))
    }

    impl PartialSchema for SecretField {
        fn schema() -> RefOr<Schema> {
            OneOfBuilder::new()
                .description(Some(
                    "A secret: exactly one of a reference to the deployment configuration, a write-only value and the stored value. A read never returns a value.",
                ))
                .item(form(
                    "ref",
                    ObjectBuilder::new()
                        .schema_type(Type::String)
                        .examples(["STUFFCLOUD_SECRET_SMTP"]),
                    "The secret is this variable of the deployment configuration (or the file named by it with _FILE appended): STUFFCLOUD_SECRET_ and then capital letters, digits and _. A stored value is deleted",
                ))
                .item(form(
                    "value",
                    ObjectBuilder::new()
                        .schema_type(Type::String)
                        .format(Some(SchemaFormat::Custom("secret".to_owned())))
                        .write_only(true),
                    "Write-only: store this value, encrypted (1 to 1024 bytes, no control character). It is never returned",
                ))
                .item(form(
                    "stored",
                    ObjectBuilder::new()
                        .schema_type(Type::Boolean)
                        .enum_values(Some([true])),
                    "A value is stored; in a write: keep it",
                ))
                .into()
        }
    }

    impl ToSchema for SecretField {
        fn name() -> Cow<'static, str> {
            Cow::Borrowed("SecretField")
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn parse(value: Value) -> Result<SecretField, String> {
        serde_json::from_value(value).map_err(|error| error.to_string())
    }

    /// #477: what somebody wrote into the database by hand may be the secret itself.
    #[test]
    fn only_what_the_app_stores_is_shown() {
        for safe in [
            json!(null),
            json!({"stored": true}),
            json!({"ref": "STUFFCLOUD_SECRET_SMTP"}),
        ] {
            assert_eq!(shown(&safe), safe);
        }
        for foreign in [
            json!("canary"),
            json!(1),
            json!({"value": "canary"}),
            json!({"ref": "canary"}),
            json!({"stored": "canary"}),
            json!({"stored": true, "value": "canary"}),
            json!(["canary"]),
            json!({}),
        ] {
            assert_eq!(shown(&foreign), json!("[redacted]"), "{foreign}");
        }
    }

    /// A resource with a secret field.
    #[derive(Debug, Serialize, Deserialize)]
    struct Sample {
        key: Option<SecretField>,
    }

    impl Writable for Sample {
        const FIELDS: &'static [&'static str] = &["key"];
        const SECRETS: &'static [SecretSlot<Self>] = &[SecretSlot {
            field: "key",
            get: |sample| sample.key.as_ref(),
            binding: &[],
        }];
    }

    #[test]
    fn a_secret_never_prints_its_value() {
        let secret = Secret::new("hunter2".to_owned());
        assert_eq!(secret.expose(), "hunter2");
        assert_eq!(format!("{secret:?} {secret}"), "[redacted] [redacted]");
        let field = SecretField::Value(secret);
        assert_eq!(format!("{field:?}"), "Value([redacted])");
    }

    #[test]
    fn secrets_compare_by_value() {
        let secret = |text: &str| Secret::new(text.to_owned());
        assert_eq!(secret("a"), secret("a"));
        assert_ne!(secret("a"), secret("b"));
        assert_ne!(secret("a"), secret("aa"));
    }

    #[test]
    fn a_storable_value_has_1_to_1024_bytes_and_no_control_character() {
        let ok = |text: &str| Secret::new(text.to_owned()).is_storable();
        assert!(!ok(""));
        assert!(ok("x"));
        assert!(ok(" p\u{e4}ss word "));
        assert!(ok(&"x".repeat(MAX_SECRET_LEN)));
        assert!(!ok(&"x".repeat(MAX_SECRET_LEN + 1)));
        // Bytes, not characters.
        assert!(ok(&"\u{e4}".repeat(MAX_SECRET_LEN / 2)));
        assert!(!ok(&"\u{e4}".repeat(MAX_SECRET_LEN / 2 + 1)));
        for bad in ["a\n", "a\r\n", "a\0b", "a\tb", "a\u{85}"] {
            assert!(!ok(bad), "{bad:?}");
        }
        assert!(SECRET_VALUE_MESSAGE.contains(&format!("1 to {MAX_SECRET_LEN} bytes")));
    }

    #[test]
    fn the_three_forms_parse() {
        assert_eq!(
            parse(json!({"ref": "STUFFCLOUD_SECRET_SMTP"})),
            Ok(SecretField::Ref(SecretRef {
                name: "STUFFCLOUD_SECRET_SMTP".to_owned()
            }))
        );
        // Whatever the text is: names and values are only checked later, by `check`.
        assert_eq!(
            parse(json!({"ref": ""})),
            Ok(SecretField::Ref(SecretRef {
                name: String::new()
            }))
        );
        assert_eq!(
            parse(json!({"value": "hunter2"})),
            Ok(SecretField::Value(Secret::new("hunter2".to_owned())))
        );
        assert_eq!(parse(json!({"stored": true})), Ok(SecretField::Stored));
    }

    #[test]
    fn anything_else_is_refused_without_repeating_it() {
        for bad in [
            json!({}),
            json!({"ref": 5}),
            json!({"ref": null}),
            json!({"ref": {"value": "hunter2"}}),
            json!({"ref": ["STUFFCLOUD_SECRET_SMTP"]}),
            json!({"value": 7}),
            json!({"value": null}),
            json!({"value": ["hunter2"]}),
            json!({"stored": false}),
            json!({"stored": "hunter2"}),
            json!({"stored": 1}),
            json!({"hunter2": true}),
            json!({"Value": "hunter2"}),
            json!({"ref": "STUFFCLOUD_SECRET_SMTP", "value": "hunter2"}),
            json!({"stored": true, "value": "hunter2"}),
            json!({"ref": "STUFFCLOUD_SECRET_SMTP", "stored": true}),
            json!("hunter2"),
            json!(["hunter2"]),
            json!(7),
            json!(true),
            json!(null),
        ] {
            assert_eq!(
                parse(bad.clone()),
                Err(SECRET_SHAPE_MESSAGE.to_owned()),
                "{bad}"
            );
        }
    }

    #[test]
    fn a_value_serialises_as_stored() {
        let text = |field: &SecretField| serde_json::to_string(field).unwrap();
        assert_eq!(
            text(&SecretField::Value(Secret::new("hunter2".to_owned()))),
            r#"{"stored":true}"#
        );
        assert_eq!(text(&SecretField::Stored), r#"{"stored":true}"#);
        assert_eq!(
            text(&SecretField::Ref(SecretRef {
                name: "STUFFCLOUD_SECRET_X".to_owned()
            })),
            r#"{"ref":"STUFFCLOUD_SECRET_X"}"#
        );
    }

    #[test]
    fn a_bad_field_is_reported_at_its_member() {
        let at = JsonPointer::root().key("password");
        let check = |value: Value| {
            parse(value)
                .unwrap()
                .check(&at)
                .map(|e| (e.pointer.as_str().to_owned(), e.code, e.detail))
        };
        assert_eq!(check(json!({"stored": true})), None);
        assert_eq!(check(json!({"value": "hunter2"})), None);
        assert_eq!(check(json!({"ref": "STUFFCLOUD_SECRET_SMTP"})), None);
        assert_eq!(
            check(json!({"ref": "PATH"})),
            Some((
                "/password/ref".to_owned(),
                FieldErrorCode::InvalidValue,
                "a secret reference must start with STUFFCLOUD_SECRET_".to_owned()
            ))
        );
        assert_eq!(
            check(json!({"value": "hunter2\n"})),
            Some((
                "/password/value".to_owned(),
                FieldErrorCode::InvalidValue,
                SECRET_VALUE_MESSAGE.to_owned()
            ))
        );
    }

    #[test]
    fn a_changed_binding_is_found() {
        let before = r#"{"host":"a","port":1,"from":"x"}"#;
        let changed = |after: &str| changed_binding(before, after, &["host", "port"]);
        assert_eq!(
            changed(r#"{"host":"a","port":1,"from":"y"}"#),
            Vec::<&str>::new()
        );
        assert_eq!(changed(r#"{"host":"b","port":1}"#), ["host"]);
        assert_eq!(changed(r#"{"host":"a","port":2}"#), ["port"]);
        assert_eq!(changed(r#"{"host":"a"}"#), ["port"]);
        assert_eq!(changed("{}"), ["host", "port"]);
        // Unreadable, or missing on both sides: not known to be the same.
        assert_eq!(changed("{"), ["host", "port"]);
        assert_eq!(changed_binding("", before, &["host"]), ["host"]);
        assert_eq!(changed_binding("", "", &["host"]), ["host"]);
        assert_eq!(changed_binding("{}", "{}", &["host"]), ["host"]);
        assert_eq!(changed_binding("", "", &[]), Vec::<&str>::new());
    }

    #[test]
    fn the_bound_values_are_one_unambiguous_text() {
        let binding = ["host", "port"];
        assert_eq!(
            bound_values(r#"{"port": 1, "x": 2, "host": "a\"b"}"#, &binding),
            r#"[["host","a\"b"],["port",1]]"#
        );
        assert_eq!(bound_values("{}", &[]), "[]");
        // Missing, null and a text that looks like the rest of the list are three things.
        let texts = [
            "{",
            r#"{"host":"a"}"#,
            r#"{"host":"a","port":null}"#,
            r#"{"host":"a","port":"1"}"#,
            r#"{"host":"a","port":1}"#,
            r#"{"host":"a\"],[\"port\",1"}"#,
        ]
        .map(|body| bound_values(body, &binding));
        assert_eq!(texts[0], r#"[["host"],["port"]]"#);
        for (index, text) in texts.iter().enumerate() {
            assert!(!texts[..index].contains(text), "{text}");
        }
    }

    #[test]
    fn a_file_holds_no_value_and_a_first_start_has_nothing_stored() {
        let found = |errors: Vec<FieldError>| -> Vec<(String, String)> {
            errors
                .into_iter()
                .map(|e| {
                    assert_eq!(e.code, FieldErrorCode::InvalidValue);
                    (e.pointer.as_str().to_owned(), e.detail)
                })
                .collect()
        };
        for (field, values, stored) in [
            (json!(null), 0, 0),
            (json!({"ref": "STUFFCLOUD_SECRET_X"}), 0, 0),
            (json!({"value": "hunter2"}), 1, 0),
            (json!({"stored": true}), 0, 1),
        ] {
            let sample: Sample = serde_json::from_value(json!({"key": field})).unwrap();
            let in_file = found(values_in(&sample));
            assert_eq!(in_file.len(), values, "{sample:?}");
            for error in in_file {
                assert_eq!(
                    error,
                    ("/key/value".to_owned(), DECLARATIVE_MESSAGE.to_owned())
                );
            }
            let at_start = found(stored_in(&sample));
            assert_eq!(at_start.len(), stored, "{sample:?}");
            for error in at_start {
                assert_eq!(
                    error,
                    ("/key/stored".to_owned(), NOTHING_STORED_MESSAGE.to_owned())
                );
            }
        }
    }

    #[cfg(feature = "openapi")]
    #[test]
    fn the_schema_has_the_three_forms_and_marks_the_value() {
        use utoipa::{PartialSchema, ToSchema};
        assert_eq!(SecretField::name(), "SecretField");
        let schema = serde_json::to_value(SecretField::schema()).unwrap();
        let forms = schema["oneOf"].as_array().unwrap();
        let members: Vec<&str> = forms
            .iter()
            .map(|form| form["required"][0].as_str().unwrap())
            .collect();
        assert_eq!(members, ["ref", "value", "stored"]);
        let value = &forms[1]["properties"]["value"];
        assert_eq!(value["format"], "secret");
        assert_eq!(value["writeOnly"], true);
        assert_eq!(forms[2]["properties"]["stored"]["enum"], json!([true]));
    }
}
