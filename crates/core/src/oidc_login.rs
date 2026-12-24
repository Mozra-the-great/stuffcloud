//! The request documents of a login through the provider (A-06, ADR 0043) and the numbers it is bounded by.
//!
//! What the provider sent back came through the browser of whoever started the login, so it is a text
//! of a stranger: everything is bounded here, before it is looked up or sent anywhere.

use std::fmt;

use serde::Deserialize;

use crate::account::{Login, token_field};
use crate::body::Action;
use crate::field::{FieldError, FieldErrorCode, JsonPointer};
use crate::oidc::MAX_URL_LEN;

/// How long an open login can be finished after it was started: 10 minutes, enough to log in to the
/// provider with a second factor there.
pub const FLOW_TTL_MS: i64 = 600_000;

/// Longest authorization code in bytes; those of real providers have up to about 1,000.
pub const MAX_CODE_LEN: usize = 4096;

/// How many login names somebody may try for a new account before they log in to the provider again.
pub const MAX_NAME_TRIES: u32 = 5;

/// What the provider sent back to the page `/login/oidc`, as it is posted to the API.
#[derive(Clone, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(deny_unknown_fields)]
pub struct ProviderAnswer {
    /// The parameter `state`.
    #[cfg_attr(
        feature = "openapi",
        schema(example = "0f1e2d3c4b5a69788796a5b4c3d2e1f00f1e2d3c4b5a69788796a5b4c3d2e1f0")
    )]
    pub state: String,
    /// The parameter `code`.
    pub code: String,
    /// The parameter `iss`, when there is one.
    #[serde(default)]
    pub iss: Option<String>,
}

/// Shows no field.
impl fmt::Debug for ProviderAnswer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ProviderAnswer").finish_non_exhaustive()
    }
}

/// A field error for a text that has not 1 to `max` visible ASCII characters (or spaces).
fn printable(text: &str, max: usize, field: &str, errors: &mut Vec<FieldError>) {
    let fits = (1..=max).contains(&text.len());
    if !fits || !text.bytes().all(|byte| (b' '..=b'~').contains(&byte)) {
        errors.push(FieldError::new(
            JsonPointer::root().key(field),
            FieldErrorCode::InvalidValue,
            format!("{field} must have 1 to {max} printable ASCII characters"),
        ));
    }
}

impl Action for ProviderAnswer {
    const REQUIRED: &'static [&'static str] = &["state", "code"];
    const OPTIONAL: &'static [&'static str] = &["iss"];

    fn validate(&self) -> Vec<FieldError> {
        let mut errors = Vec::new();
        token_field(&self.state, "state", &mut errors);
        printable(&self.code, MAX_CODE_LEN, "code", &mut errors);
        if let Some(issuer) = &self.iss {
            printable(issuer, MAX_URL_LEN, "iss", &mut errors);
        }
        errors
    }
}

/// The login name somebody chose whose own name at the provider is taken here, or is no login name.
#[derive(Clone, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(deny_unknown_fields)]
pub struct ProviderAccountRequest {
    /// The `ticket` of the answer that asked for a name.
    #[cfg_attr(
        feature = "openapi",
        schema(example = "0f1e2d3c4b5a69788796a5b4c3d2e1f00f1e2d3c4b5a69788796a5b4c3d2e1f0")
    )]
    pub ticket: String,
    /// The login name.
    #[cfg_attr(feature = "openapi", schema(example = "alice"))]
    pub login: String,
}

/// Leaves the ticket out.
impl fmt::Debug for ProviderAccountRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ProviderAccountRequest")
            .field("login", &self.login)
            .finish_non_exhaustive()
    }
}

impl Action for ProviderAccountRequest {
    const REQUIRED: &'static [&'static str] = &["ticket", "login"];
    const OPTIONAL: &'static [&'static str] = &[];

    fn validate(&self) -> Vec<FieldError> {
        let mut errors = Vec::new();
        token_field(&self.ticket, "ticket", &mut errors);
        if let Err(error) = Login::parse(&self.login) {
            errors.push(FieldError::new(
                JsonPointer::root().key("login"),
                FieldErrorCode::InvalidValue,
                error.to_string(),
            ));
        }
        errors
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::body::{BodyError, parse_action};

    const TOKEN: &str = "0f1e2d3c4b5a69788796a5b4c3d2e1f00f1e2d3c4b5a69788796a5b4c3d2e1f0";

    fn errors<T: Action + fmt::Debug>(body: &serde_json::Value) -> Vec<(String, String)> {
        match parse_action::<T>(body.to_string().as_bytes()) {
            Err(BodyError::Invalid(errors)) => errors
                .into_iter()
                .map(|error| (error.pointer.as_str().to_owned(), error.detail))
                .collect(),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn the_answer_of_a_provider() {
        let read = |body: serde_json::Value| -> ProviderAnswer {
            parse_action(body.to_string().as_bytes()).unwrap()
        };
        let answer = read(serde_json::json!({ "state": TOKEN, "code": "c 1~" }));
        assert_eq!((answer.code.as_str(), answer.iss), ("c 1~", None));
        for body in [
            serde_json::json!({ "state": TOKEN, "code": "c".repeat(MAX_CODE_LEN) }),
            serde_json::json!({ "state": TOKEN, "code": "c", "iss": null }),
            serde_json::json!({ "state": TOKEN, "code": "c", "iss": "i".repeat(MAX_URL_LEN) }),
        ] {
            let _read = read(body);
        }
        let code = |text: String| {
            errors::<ProviderAnswer>(&serde_json::json!({ "state": TOKEN, "code": text }))
        };
        let wrong = [(
            "/code".to_owned(),
            "code must have 1 to 4096 printable ASCII characters".to_owned(),
        )];
        for text in [
            String::new(),
            "c".repeat(MAX_CODE_LEN + 1),
            "c\n".to_owned(),
            "c\u{7f}".to_owned(),
            "\u{e4}".to_owned(),
        ] {
            assert_eq!(code(text.clone()), wrong, "{text:?}");
        }
        assert_eq!(
            errors::<ProviderAnswer>(&serde_json::json!({ "state": "x", "code": "c", "iss": "" })),
            [
                (
                    "/state".to_owned(),
                    crate::token::Token::parse(b"x").unwrap_err().to_string()
                ),
                (
                    "/iss".to_owned(),
                    "iss must have 1 to 512 printable ASCII characters".to_owned()
                ),
            ]
        );
        let missing: Vec<String> = errors::<ProviderAnswer>(&serde_json::json!({ "more": 1 }))
            .into_iter()
            .map(|(pointer, _detail)| pointer)
            .collect();
        for field in ["/state", "/code", "/more"] {
            assert!(missing.contains(&field.to_owned()), "{field}");
        }
    }

    #[test]
    fn the_name_of_a_new_account() {
        let read: ProviderAccountRequest = parse_action(
            serde_json::json!({ "ticket": TOKEN, "login": "alice" })
                .to_string()
                .as_bytes(),
        )
        .unwrap();
        assert_eq!(read.login, "alice");
        let fields: Vec<String> = errors::<ProviderAccountRequest>(
            &serde_json::json!({ "ticket": "", "login": "\u{202e}root" }),
        )
        .into_iter()
        .map(|(pointer, _detail)| pointer)
        .collect();
        assert_eq!(fields, ["/ticket", "/login"]);
    }

    #[test]
    fn debug_output_holds_no_secret() {
        let answer = ProviderAnswer {
            state: TOKEN.to_owned(),
            code: "the-code".to_owned(),
            iss: None,
        };
        assert_eq!(format!("{answer:?}"), "ProviderAnswer { .. }");
        let request = ProviderAccountRequest {
            ticket: TOKEN.to_owned(),
            login: "alice".to_owned(),
        };
        assert_eq!(
            format!("{request:?}"),
            "ProviderAccountRequest { login: \"alice\", .. }"
        );
    }

    #[test]
    fn the_numbers() {
        assert_eq!(FLOW_TTL_MS, 10 * 60 * 1000);
        assert_eq!(MAX_NAME_TRIES, 5);
    }
}
