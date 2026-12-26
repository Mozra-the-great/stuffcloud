//! The settings group `tools` (A-09, ADR 0038): which tools of the toolbox an admin switched off.
//!
//! The tools are part of the static web app and run in the browser; the server only knows their
//! ids ([`TOOL_IDS`]). The group can take tools away, never add one, and it is no access rule: the
//! code of a tool stays readable for whoever can load the app.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::body::{Rule, Writable};
use crate::field::{FieldError, FieldErrorCode, JsonPointer};
use crate::query::quoted;

/// The id of every tool, sorted: the directories below `web/apps/web/src/tools`. A web test compares
/// this list, through the `OpenAPI` document, with the manifests there, so a new or renamed tool
/// fails CI until it is changed here.
pub const TOOL_IDS: [&str; 34] = [
    "base64",
    "color",
    "cron",
    "diff",
    "hash",
    "image-background",
    "image-convert",
    "image-edit",
    "image-pixelate",
    "images-to-pdf",
    "json-formatter",
    "json-yaml-xml",
    "jwt",
    "lorem",
    "mac",
    "markdown",
    "password",
    "pdf-compress",
    "pdf-merge",
    "pdf-metadata",
    "pdf-pages",
    "pdf-protect",
    "pdf-split",
    "pdf-to-images",
    "qr",
    "regex",
    "sql-formatter",
    "subnet",
    "textops",
    "timestamp",
    "unit-converter",
    "url",
    "user-agent",
    "uuid",
];

/// Settings group `tools`: the tools an admin switched off. A group that was never written means
/// that none is. Its `GET` is public: the web app reads it before anyone logs in, and it holds
/// nothing private.
///
/// A write takes only ids of [`TOOL_IDS`], each once: a typo must not leave a tool switched on. The
/// ids are kept as text, so a stored list still reads after an update that dropped a tool; who
/// reads it ignores ids it does not know.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(deny_unknown_fields)]
pub struct ToolSwitches {
    /// The ids of the tools that are switched off, in the order they were written.
    #[cfg_attr(feature = "openapi", schema(value_type = Vec<schema::ToolId>, example = json!(["jwt", "pdf-protect"])))]
    pub disabled: Vec<String>,
}

impl ToolSwitches {
    /// Name of the settings group in URLs and configuration files.
    pub const GROUP: &'static str = "tools";

    /// The one rule: ids of tools, none twice.
    fn check_ids(&self) -> Vec<FieldError> {
        let field = JsonPointer::root().key("disabled");
        let mut errors = Vec::new();
        let mut first_seen: HashMap<&str, usize> = HashMap::new();
        for (index, id) in self.disabled.iter().enumerate() {
            if !TOOL_IDS.contains(&id.as_str()) {
                errors.push(FieldError::new(
                    field.index(index),
                    FieldErrorCode::InvalidValue,
                    format!("{} is not the id of a tool", quoted(id)),
                ));
            } else if let Some(first) = first_seen.get(id.as_str()) {
                errors.push(FieldError::new(
                    field.index(index),
                    FieldErrorCode::Duplicate,
                    format!("{} is already listed at /disabled/{first}", quoted(id)),
                ));
            } else {
                let _ = first_seen.insert(id, index);
            }
        }
        errors
    }
}

impl Writable for ToolSwitches {
    const FIELDS: &'static [&'static str] = &["disabled"];
    const RULES: &'static [Rule<Self>] = &[Self::check_ids];
}

#[cfg(feature = "openapi")]
mod schema {
    use utoipa::openapi::{ObjectBuilder, RefOr, Schema, Type};
    use utoipa::{PartialSchema, ToSchema};

    /// The `OpenAPI` schema of an id: one of [`super::TOOL_IDS`].
    pub(super) struct ToolId;

    impl PartialSchema for ToolId {
        fn schema() -> RefOr<Schema> {
            ObjectBuilder::new()
                .schema_type(Type::String)
                .description(Some(
                    "The id of a tool. A read may also return the id of a tool that a newer version no longer has; ignore an id you do not know",
                ))
                .enum_values(Some(super::TOOL_IDS))
                .into()
        }
    }

    impl ToSchema for ToolId {}
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::body::{canonical, parse_writable};

    fn switches(ids: &[&str]) -> ToolSwitches {
        ToolSwitches {
            disabled: ids.iter().map(|id| (*id).to_owned()).collect(),
        }
    }

    #[test]
    fn the_ids_are_sorted_and_unique() {
        assert!(TOOL_IDS.is_sorted_by(|a, b| a < b));
    }

    #[test]
    fn none_one_and_all_tools_can_be_switched_off() {
        assert_eq!(ToolSwitches::default(), switches(&[]));
        for ids in [&[][..], &["uuid"], &["uuid", "base64"], &TOOL_IDS] {
            assert_eq!(switches(ids).validate(), Vec::new(), "{ids:?}");
        }
    }

    #[test]
    fn every_unknown_and_repeated_id_is_reported() {
        assert_eq!(
            switches(&["jwt", "JWT", "", "qr", "jwt", "nope", "nope"]).validate(),
            vec![
                FieldError::new(
                    JsonPointer::root().key("disabled").index(1),
                    FieldErrorCode::InvalidValue,
                    "\"JWT\" is not the id of a tool"
                ),
                FieldError::new(
                    JsonPointer::root().key("disabled").index(2),
                    FieldErrorCode::InvalidValue,
                    "\"\" is not the id of a tool"
                ),
                FieldError::new(
                    JsonPointer::root().key("disabled").index(4),
                    FieldErrorCode::Duplicate,
                    "\"jwt\" is already listed at /disabled/0"
                ),
                FieldError::new(
                    JsonPointer::root().key("disabled").index(5),
                    FieldErrorCode::InvalidValue,
                    "\"nope\" is not the id of a tool"
                ),
                FieldError::new(
                    JsonPointer::root().key("disabled").index(6),
                    FieldErrorCode::InvalidValue,
                    "\"nope\" is not the id of a tool"
                ),
            ]
        );
    }

    #[test]
    fn the_order_is_kept_and_a_stored_unknown_id_still_reads() {
        let parsed: ToolSwitches = parse_writable(br#"{"disabled":["url","cron"]}"#).unwrap();
        assert_eq!(canonical(&parsed), r#"{"disabled":["url","cron"]}"#);
        let stored: ToolSwitches =
            serde_json::from_value(json!({"disabled": ["dropped-tool"]})).unwrap();
        assert_eq!(stored, switches(&["dropped-tool"]));
        assert_eq!(ToolSwitches::GROUP, "tools");
    }

    #[cfg(feature = "openapi")]
    #[test]
    fn the_schema_lists_the_ids() {
        use utoipa::PartialSchema;
        let schema = serde_json::to_value(schema::ToolId::schema()).unwrap();
        assert_eq!(schema["type"], "string");
        assert_eq!(schema["enum"], json!(TOOL_IDS.to_vec()));
    }
}
