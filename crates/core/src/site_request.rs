//! What a client sends about its hosted sites (H-05, SPEC 8, ADR 0057): the writable shape of a site, the documents of its
//! actions, and the query of a list of sites.

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::account::{
    MAX_PASSWORD_BYTES, PasswordContext, PasswordPolicy, bounded, normalize_password,
};
use crate::api_token::parse_timestamp;
use crate::body::{Action, Writable};
use crate::field::{FieldError, FieldErrorCode, JsonPointer};
use crate::hosting::Visibility;
use crate::lifetime::{Lifetime, Preset};
use crate::list_query::{
    DEFAULT_PAGE, ListQueryError, PAGE_RULE, Parameter, find, page, read, read_up_to, text,
};
use crate::path::MAX_PATH_BYTES;
use crate::zone::Domain;

/// `PUT /api/v1/sites/{domain}/{name}`: everything about a site that its owner sets as a state. The rest are actions:
/// they depend on what the site is at the moment, or on the time.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(deny_unknown_fields)]
pub struct SiteSpec {
    /// Who may see it. `public` needs a zone that allows it.
    pub visibility: Visibility,
}

impl Writable for SiteSpec {
    const FIELDS: &'static [&'static str] = &["visibility"];
}

/// `POST /api/v1/sites`: a site with a name that the server draws.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(deny_unknown_fields)]
pub struct NewSiteRequest {
    /// The domain of the zone.
    #[cfg_attr(feature = "openapi", schema(example = "example.org"))]
    pub zone: String,
    /// Who may see it.
    pub visibility: Visibility,
}

impl Action for NewSiteRequest {
    const REQUIRED: &'static [&'static str] = &["zone", "visibility"];
    const OPTIONAL: &'static [&'static str] = &[];

    fn validate(&self) -> Vec<FieldError> {
        zone_errors(&self.zone)
    }
}

fn zone_errors(zone: &str) -> Vec<FieldError> {
    Domain::parse(zone)
        .err()
        .map(|error| {
            FieldError::new(
                JsonPointer::root().key("zone"),
                FieldErrorCode::InvalidValue,
                format!("this is not the domain of a zone: {error}"),
            )
        })
        .into_iter()
        .collect()
}

/// `POST /api/v1/anonymous-sites`: a site without an account (ADR 0083). It has no `visibility`: such a site is internal, and there is
/// nothing to choose.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(deny_unknown_fields)]
pub struct NewAnonymousSiteRequest {
    /// The domain of the zone. It has to allow sites without an account.
    #[cfg_attr(feature = "openapi", schema(example = "example.org"))]
    pub zone: String,
}

impl Action for NewAnonymousSiteRequest {
    const REQUIRED: &'static [&'static str] = &["zone"];
    const OPTIONAL: &'static [&'static str] = &[];

    fn validate(&self) -> Vec<FieldError> {
        zone_errors(&self.zone)
    }
}

/// A lifetime as clients write it: the name of a [`Preset`], or the end as a time (RFC 3339, UTC). `None`: neither.
#[must_use]
pub fn parse_lifetime(text: &str) -> Option<Lifetime> {
    Preset::ALL
        .into_iter()
        .find(|preset| preset.as_str() == text)
        .map(Lifetime::Preset)
        .or_else(|| parse_timestamp(text).ok().map(Lifetime::Until))
}

fn lifetime_errors(text: Option<&str>) -> Vec<FieldError> {
    if text.is_none_or(|text| parse_lifetime(text).is_some()) {
        Vec::new()
    } else {
        vec![FieldError::new(
            JsonPointer::root().key("lifetime"),
            FieldErrorCode::InvalidValue,
            "a lifetime is 1h, 1d, 7d, 30d, permanent, or a time such as 2030-01-31T12:00:00Z",
        )]
    }
}

/// `PUT /api/v1/sites/{domain}/{name}/lifetime`: another end, counted from now.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(deny_unknown_fields)]
pub struct LifetimeRequest {
    /// `1h`, `1d`, `7d`, `30d`, `permanent`, or the end as a time (RFC 3339, UTC).
    #[cfg_attr(feature = "openapi", schema(example = "30d"))]
    pub lifetime: String,
}

impl LifetimeRequest {
    /// The lifetime; `None` for one that [`Action::validate`] refuses.
    #[must_use]
    pub fn chosen(&self) -> Option<Lifetime> {
        parse_lifetime(&self.lifetime)
    }
}

impl Action for LifetimeRequest {
    const REQUIRED: &'static [&'static str] = &["lifetime"];
    const OPTIONAL: &'static [&'static str] = &[];

    fn validate(&self) -> Vec<FieldError> {
        lifetime_errors(Some(&self.lifetime))
    }
}

/// The shortest password of a site, in characters. Less than for an account ([`crate::account::DEFAULT_MIN_PASSWORD_CHARS`]): it
/// is passed on to visitors, opens one site, and `edge` lets all visitors together try about two a second on each listener (ADR 0060). A phrase
/// that somebody can say on the telephone should be possible.
pub const MIN_SITE_PASSWORD_CHARS: usize = 8;

/// `PUT /api/v1/sites/{domain}/{name}/password`.
#[derive(Clone, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(deny_unknown_fields)]
pub struct SitePasswordRequest {
    /// The password: 8 to 256 characters.
    #[cfg_attr(feature = "openapi", schema(example = "tomatoes in may"))]
    pub password: String,
}

/// Leaves the password out.
impl fmt::Debug for SitePasswordRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SitePasswordRequest")
            .finish_non_exhaustive()
    }
}

/// Every rule that a password of a site breaks. `breached`: it is on the list of the operator.
#[must_use]
pub fn site_password_errors(password: &str, breached: bool) -> Vec<FieldError> {
    let mut errors = Vec::new();
    bounded(password, MAX_PASSWORD_BYTES, "password", &mut errors);
    if !errors.is_empty() {
        return errors;
    }
    let pointer = JsonPointer::root().key("password");
    // Nobody can type one into the form of `edge`.
    if password.chars().any(char::is_control) {
        errors.push(FieldError::new(
            pointer.clone(),
            FieldErrorCode::InvalidValue,
            "the password must not have line breaks or other control characters",
        ));
    }
    // There is no account to compare it with.
    let nobody = PasswordContext {
        login: "",
        email: None,
    };
    let policy = PasswordPolicy::new(MIN_SITE_PASSWORD_CHARS).unwrap_or_default();
    errors.extend(policy.field_errors(password, &nobody, breached, &pointer));
    errors
}

/// The error of a password that is the name of its site or the address `<name>.<site base>`, in any case: the first thing that somebody
/// tries. The request does not say which site it is, so this comes once the site is known.
#[must_use]
pub fn site_password_names_site(password: &str, name: &str, address: &str) -> Option<FieldError> {
    let folded = normalize_password(password).to_lowercase();
    let is = |text: &str| folded == text.to_lowercase();
    (is(name) || is(address)).then(|| {
        FieldError::new(
            JsonPointer::root().key("password"),
            FieldErrorCode::InvalidValue,
            "the password must not be the name or the address of the site",
        )
    })
}

impl Action for SitePasswordRequest {
    const REQUIRED: &'static [&'static str] = &["password"];
    const OPTIONAL: &'static [&'static str] = &[];

    fn validate(&self) -> Vec<FieldError> {
        site_password_errors(&self.password, false)
    }
}

/// `POST /api/v1/sites/{domain}/{name}/text/to-files`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(deny_unknown_fields)]
pub struct ToFilesRequest {
    /// Whether the files may be served with another type than the plain text that they are now: `true` is needed as soon as one of them
    /// would be, and then `If-Match` has to say which text that is about. A dry run says which files these are. Absent: `false`.
    #[serde(default)]
    pub accept_types: bool,
}

impl Action for ToFilesRequest {
    const REQUIRED: &'static [&'static str] = &[];
    const OPTIONAL: &'static [&'static str] = &["accept_types"];
}

/// `POST .../versions/{version}/publish`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(deny_unknown_fields)]
pub struct PublishRequest {
    /// As in a [`LifetimeRequest`]. Absent or `null`: a site that is online or was taken offline keeps its end; one that was
    /// never published, or is over, gets the default of the instance.
    #[serde(default)]
    #[cfg_attr(feature = "openapi", schema(example = "30d"))]
    pub lifetime: Option<String>,
}

impl PublishRequest {
    /// The lifetime; `None` when none was chosen.
    #[must_use]
    pub fn chosen(&self) -> Option<Lifetime> {
        self.lifetime.as_deref().and_then(parse_lifetime)
    }
}

impl Action for PublishRequest {
    const REQUIRED: &'static [&'static str] = &[];
    const OPTIONAL: &'static [&'static str] = &["lifetime"];

    fn validate(&self) -> Vec<FieldError> {
        lifetime_errors(self.lifetime.as_deref())
    }
}

/// The query string of `PUT /api/v1/sites/{domain}/{name}/text`. None says anything about the text itself, so they are not in its
/// document.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TextQuery {
    /// `dry_run=true`: validate and report, change nothing.
    pub dry_run: bool,
    /// As in a [`PublishRequest`]: the end of the site from now on.
    pub lifetime: Option<Lifetime>,
    /// `replace_files=true`: the text may take the place of the files of the site, which are gone then (ADR 0071).
    pub replace_files: bool,
}

/// The parameters of a [`TextQuery`].
const TEXT_PARAMETERS: [Parameter; 3] = [
    DRY_RUN,
    Parameter::new(
        "lifetime",
        "1h, 1d, 7d, 30d, permanent, or a time such as 2030-01-31T12:00:00Z",
    ),
    Parameter::new("replace_files", "true or false"),
];

/// Those for a site without an account.
const ANONYMOUS_TEXT_PARAMETERS: [Parameter; 2] = [
    DRY_RUN,
    Parameter::new(
        "lifetime",
        "1h, 1d, 7d, 30d, or a time such as 2030-01-31T12:00:00Z",
    ),
];

const DRY_RUN: Parameter = Parameter::new("dry_run", "true or false");

impl TextQuery {
    /// Parses the query string (`None`: the URL had no `?`), as strict as every other.
    ///
    /// # Errors
    ///
    /// See [`ListQueryError`].
    pub fn parse(query: Option<&str>) -> Result<Self, ListQueryError> {
        Self::parse_with(query, &TEXT_PARAMETERS)
    }

    /// As [`TextQuery::parse`], for a site without an account: it is a text from its first version on or never, so there is no `replace_files`.
    ///
    /// # Errors
    ///
    /// See [`ListQueryError`].
    pub fn parse_anonymous(query: Option<&str>) -> Result<Self, ListQueryError> {
        Self::parse_with(query, &ANONYMOUS_TEXT_PARAMETERS)
    }

    fn parse_with(
        query: Option<&str>,
        parameters: &'static [Parameter],
    ) -> Result<Self, ListQueryError> {
        let mut parsed = Self::default();
        read(query, parameters, |name, value| {
            let known = find(parameters, name)?;
            let invalid = || ListQueryError::Invalid(known);
            let flag = || match value {
                "true" => Ok(true),
                "false" => Ok(false),
                _ => Err(invalid()),
            };
            match known.name {
                "dry_run" => parsed.dry_run = flag()?,
                "replace_files" => parsed.replace_files = flag()?,
                _ => parsed.lifetime = Some(parse_lifetime(value).ok_or_else(invalid)?),
            }
            Ok(())
        })?;
        Ok(parsed)
    }
}

/// Whether the owner of a site may host it where it is (#525).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HostingFilter {
    /// Yes.
    Allowed,
    /// Not any more: the site is online for the rest of its seven days, or offline since.
    Lost,
}

/// Which sites to list, by id.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SiteQuery {
    /// Continue after the site with this id, which need not exist any more.
    pub after: i64,
    /// Most sites to return, 1 to [`crate::list_query::MAX_PAGE`].
    pub limit: u16,
    /// Only those whose owner has the right to host them, or has lost it; `None`: all.
    pub hosting: Option<HostingFilter>,
}

impl Default for SiteQuery {
    fn default() -> Self {
        Self {
            after: 0,
            limit: DEFAULT_PAGE,
            hosting: None,
        }
    }
}

/// The parameters of the list; the command line takes the same as options.
pub const PARAMETERS: [Parameter; 3] = [
    Parameter::new("after", "the id a page continues after"),
    Parameter::new("limit", PAGE_RULE),
    Parameter::new("hosting", "allowed or lost"),
];

/// An id: digits only.
fn id(value: &str) -> Option<i64> {
    if !value.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    value.parse().ok()
}

impl SiteQuery {
    /// Sets the parameter `name` to the decoded `value`, for the query string and for the options of the command line.
    ///
    /// # Errors
    ///
    /// [`ListQueryError::Unknown`] and [`ListQueryError::Invalid`].
    pub fn set(&mut self, name: &str, value: &str) -> Result<(), ListQueryError> {
        let known = find(&PARAMETERS, name)?;
        let invalid = ListQueryError::Invalid(known);
        match known.name {
            "after" => self.after = id(value).ok_or(invalid)?,
            "limit" => self.limit = page(value).ok_or(invalid)?,
            _ => {
                self.hosting = Some(match value {
                    "allowed" => HostingFilter::Allowed,
                    "lost" => HostingFilter::Lost,
                    _ => return Err(invalid),
                });
            }
        }
        Ok(())
    }

    /// Parses the query string (`None`: the URL had no `?`).
    ///
    /// # Errors
    ///
    /// See [`ListQueryError`].
    pub fn parse(query: Option<&str>) -> Result<Self, ListQueryError> {
        let mut parsed = Self::default();
        read(query, &PARAMETERS, |name, value| parsed.set(name, value))?;
        Ok(parsed)
    }
}

/// Longest query string of a list of files, in bytes: a path as long as any, each byte of it as `%XX`, and the rest.
pub const MAX_FILE_QUERY_LEN: usize = 3 * MAX_PATH_BYTES + 64;

/// Which files of a version or of a site to list, by path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileQuery {
    /// Continue after this path, which need not be there any more. In the order of the bytes, as the list is.
    pub after: Option<String>,
    /// Most files to return, 1 to [`crate::list_query::MAX_PAGE`].
    pub limit: u16,
}

impl Default for FileQuery {
    fn default() -> Self {
        Self {
            after: None,
            limit: DEFAULT_PAGE,
        }
    }
}

/// The parameters of a list of files.
const FILE_PARAMETERS: [Parameter; 2] = [
    Parameter::new("after", "the path a page continues after"),
    Parameter::new("limit", PAGE_RULE),
];

impl FileQuery {
    /// Parses the query string (`None`: the URL had no `?`).
    ///
    /// # Errors
    ///
    /// See [`ListQueryError`].
    pub fn parse(query: Option<&str>) -> Result<Self, ListQueryError> {
        let mut parsed = Self::default();
        read_up_to(
            MAX_FILE_QUERY_LEN,
            query,
            &FILE_PARAMETERS,
            |name, value| {
                let known = find(&FILE_PARAMETERS, name)?;
                let invalid = ListQueryError::Invalid(known);
                if known.name == "after" {
                    parsed.after = Some(text(value, MAX_PATH_BYTES).ok_or(invalid)?);
                } else {
                    parsed.limit = page(value).ok_or(invalid)?;
                }
                Ok(())
            },
        )?;
        Ok(parsed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::body::{BodyError, parse_action, parse_writable};

    #[test]
    fn a_lifetime_is_a_name_or_a_time() {
        for (text, preset) in [
            ("1h", Preset::Hour),
            ("1d", Preset::Day),
            ("7d", Preset::Week),
            ("30d", Preset::Month),
            ("permanent", Preset::Permanent),
        ] {
            assert_eq!(parse_lifetime(text), Some(Lifetime::Preset(preset)));
        }
        assert_eq!(
            parse_lifetime("1970-01-02T00:00:00Z"),
            Some(Lifetime::Until(86_400_000))
        );
        for text in ["", "2d", "1H", " 1h", "2030-01-31", "never"] {
            assert_eq!(parse_lifetime(text), None, "{text}");
        }
    }

    #[test]
    fn the_query_of_a_text() {
        let parse = |query| TextQuery::parse(query).map_err(|error| error.to_string());
        let query = |dry_run, lifetime| {
            Ok(TextQuery {
                dry_run,
                lifetime,
                replace_files: false,
            })
        };
        let week = Some(Lifetime::Preset(Preset::Week));
        assert_eq!(parse(None), query(false, None));
        assert_eq!(parse(Some("dry_run=true")), query(true, None));
        assert_eq!(parse(Some("dry_run=false&lifetime=7d")), query(false, week));
        assert_eq!(
            parse(Some("lifetime=1970-01-02T00%3A00%3A00Z")),
            query(false, Some(Lifetime::Until(86_400_000)))
        );
        assert_eq!(parse(Some("replace_files=false")), query(false, None));
        assert_eq!(
            parse(Some("replace_files=true&dry_run=true")),
            Ok(TextQuery {
                dry_run: true,
                lifetime: None,
                replace_files: true,
            })
        );
        for (text, error) in [
            ("dry_run=1", "parameter \"dry_run\" must be true or false"),
            (
                "replace_files=yes",
                "parameter \"replace_files\" must be true or false",
            ),
            (
                "lifetime=2d",
                "parameter \"lifetime\" must be 1h, 1d, 7d, 30d, permanent, or a time such as 2030-01-31T12:00:00Z",
            ),
            ("limit=1", "unknown query parameter \"limit\""),
        ] {
            assert_eq!(parse(Some(text)), Err(error.to_owned()), "{text}");
        }
        assert!(parse(Some("dry_run=true&dry_run=true")).is_err());
        // Without an account nothing is replaced and nothing is permanent.
        let parse =
            |query| TextQuery::parse_anonymous(Some(query)).map_err(|error| error.to_string());
        assert_eq!(parse("dry_run=true&lifetime=7d"), query(true, week));
        for (text, error) in [
            (
                "replace_files=false",
                "unknown query parameter \"replace_files\"",
            ),
            ("dry_run=1", "parameter \"dry_run\" must be true or false"),
            (
                "lifetime=2d",
                "parameter \"lifetime\" must be 1h, 1d, 7d, 30d, or a time such as 2030-01-31T12:00:00Z",
            ),
        ] {
            assert_eq!(parse(text), Err(error.to_owned()), "{text}");
        }
    }

    fn pointers<T: fmt::Debug>(result: Result<T, BodyError>) -> Vec<(String, String)> {
        match result {
            Err(BodyError::Invalid(errors)) => errors
                .into_iter()
                .map(|error| (error.pointer.as_str().to_owned(), error.detail))
                .collect(),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn the_documents_are_strict() {
        let spec: SiteSpec = parse_writable(br#"{"visibility":"public","meta":{}}"#).unwrap();
        assert_eq!(spec.visibility, Visibility::Public);
        assert_eq!(
            pointers(parse_writable::<SiteSpec>(b"{}"))[0].0,
            "/visibility"
        );

        let new: NewSiteRequest =
            parse_action(br#"{"zone":"example.org","visibility":"internal"}"#).unwrap();
        assert_eq!(new.zone, "example.org");
        let errors = pointers(parse_action::<NewSiteRequest>(
            br#"{"zone":"Example","visibility":"internal"}"#,
        ));
        assert_eq!(errors.len(), 1);
        assert_eq!(errors[0].0, "/zone");
        assert!(
            errors[0]
                .1
                .starts_with("this is not the domain of a zone: ")
        );
        // An anonymous site needs no name, but it cannot be asked for here either.
        let errors = pointers(parse_action::<NewSiteRequest>(
            br#"{"zone":"example.org","visibility":"internal","name":"garden"}"#,
        ));
        assert_eq!(errors[0].0, "/name");
    }

    /// ADR 0083: nothing about such a site can be chosen, so nobody can ask for a public one.
    #[test]
    fn a_site_without_an_account_has_a_zone_and_nothing_else() {
        let new: NewAnonymousSiteRequest = parse_action(br#"{"zone":"example.org"}"#).unwrap();
        assert_eq!(new.zone, "example.org");
        for (document, pointer) in [
            (&b"{}"[..], "/zone"),
            (br#"{"zone":"Example"}"#, "/zone"),
            (
                br#"{"zone":"example.org","visibility":"public"}"#,
                "/visibility",
            ),
            (
                br#"{"zone":"example.org","visibility":"internal"}"#,
                "/visibility",
            ),
            (br#"{"zone":"example.org","name":"garden"}"#, "/name"),
            (
                br#"{"zone":"example.org","lifetime":"permanent"}"#,
                "/lifetime",
            ),
        ] {
            let errors = pointers(parse_action::<NewAnonymousSiteRequest>(document));
            assert_eq!(errors.len(), 1, "{pointer}");
            assert_eq!(errors[0].0, pointer);
        }
    }

    #[test]
    fn the_password_of_a_site_can_be_said_on_the_telephone_but_not_guessed() {
        let details = |password: &str, breached| -> Vec<String> {
            let errors = site_password_errors(password, breached);
            assert!(
                errors
                    .iter()
                    .all(|error| error.pointer.as_str() == "/password")
            );
            errors.into_iter().map(|error| error.detail).collect()
        };
        let none: [String; 0] = [];
        for good in ["tomatoes", "tomatoes in may", "zwölf äp", &"ab".repeat(128)] {
            assert_eq!(details(good, false), none, "{good}");
            assert_eq!(details(good, true).len(), 1, "{good}");
        }
        for bad in ["", "tomatoe", "aaaaaaaaaaaa", &"ab".repeat(129)] {
            assert_eq!(details(bad, false).len(), 1, "{bad}");
        }
        for control in ["tomatoes\n", "tom\u{0}atoes", "tomatoes\u{85}"] {
            assert_eq!(
                details(control, false),
                ["the password must not have line breaks or other control characters"]
            );
        }
        // So long that nothing else is looked at, not even whether it has control characters.
        let long = "\n".repeat(MAX_PASSWORD_BYTES + 1);
        assert_eq!(details(&long, true).len(), 1);
    }

    #[test]
    fn the_password_of_a_site_is_not_its_name_or_address() {
        let refused = |password: &str| {
            site_password_names_site(password, "holiday-photos", "holiday-photos.example.org")
        };
        for bad in [
            "holiday-photos",
            "Holiday-Photos",
            "holiday-photos.example.org",
            "HOLIDAY-PHOTOS.EXAMPLE.ORG",
            // The same letters in full width.
            "\u{ff48}oliday-photos",
        ] {
            let error = refused(bad).unwrap();
            assert_eq!(error.pointer.as_str(), "/password");
            assert_eq!(error.code, FieldErrorCode::InvalidValue);
            assert_eq!(
                error.detail,
                "the password must not be the name or the address of the site"
            );
        }
        for good in ["holiday-photos-2026", "holiday photos", "example.org", ""] {
            assert_eq!(refused(good), None, "{good}");
        }
    }

    #[test]
    fn the_document_of_a_password_is_strict_and_keeps_quiet() {
        let request: SitePasswordRequest =
            parse_action(br#"{"password":"tomatoes in may"}"#).unwrap();
        assert_eq!(request.password, "tomatoes in may");
        assert_eq!(format!("{request:?}"), "SitePasswordRequest { .. }");
        for (body, pointer) in [
            ("{}", "/password"),
            (r#"{"password":"short"}"#, "/password"),
            (r#"{"password":null}"#, "/password"),
            (r#"{"password":"tomatoes in may","hint":"x"}"#, "/hint"),
        ] {
            let errors = pointers(parse_action::<SitePasswordRequest>(body.as_bytes()));
            assert_eq!(errors.len(), 1, "{body}");
            assert_eq!(errors[0].0, pointer, "{body}");
            assert!(!errors[0].1.contains("tomatoes"), "{body}");
        }
    }

    #[test]
    fn a_publish_may_leave_the_lifetime_out() {
        for (body, chosen) in [
            ("{}", None),
            (r#"{"lifetime":null}"#, None),
            (r#"{"lifetime":"1h"}"#, Some(Lifetime::Preset(Preset::Hour))),
        ] {
            let request: PublishRequest = parse_action(body.as_bytes()).unwrap();
            assert_eq!(request.chosen(), chosen, "{body}");
        }
        let request: LifetimeRequest = parse_action(br#"{"lifetime":"permanent"}"#).unwrap();
        assert_eq!(request.chosen(), Some(Lifetime::Preset(Preset::Permanent)));
        let wrong = br#"{"lifetime":"2d"}"#;
        for errors in [
            pointers(parse_action::<PublishRequest>(wrong)),
            pointers(parse_action::<LifetimeRequest>(wrong)),
        ] {
            assert_eq!(
                errors,
                [(
                    "/lifetime".to_owned(),
                    "a lifetime is 1h, 1d, 7d, 30d, permanent, or a time such as 2030-01-31T12:00:00Z"
                        .to_owned()
                )]
            );
        }
        assert_eq!(
            pointers(parse_action::<LifetimeRequest>(b"{}"))[0].0,
            "/lifetime"
        );
    }

    #[test]
    fn a_page_of_files() {
        let parse = |query: &str| FileQuery::parse(Some(query));
        let first = FileQuery {
            after: None,
            limit: 50,
        };
        assert_eq!(FileQuery::parse(None), Ok(first));
        assert_eq!(
            parse("limit=200&after=img%2Flogo.svg"),
            Ok(FileQuery {
                after: Some("img/logo.svg".to_owned()),
                limit: 200,
            })
        );
        // The longest path there can be, written as long as possible.
        let path = "a".repeat(1024);
        let written = "%61".repeat(1024);
        assert_eq!(
            parse(&format!("after={written}")).unwrap().after,
            Some(path)
        );
        let after = "parameter \"after\" must be the path a page continues after";
        for refused in [
            format!("after={}", "a".repeat(1025)),
            "after=%0a".to_owned(),
        ] {
            assert_eq!(parse(&refused).unwrap_err().to_string(), after);
        }
        let padded = |len: usize| parse(&"&".repeat(len));
        assert!(padded(3136).is_ok());
        assert_eq!(
            padded(3137).unwrap_err().to_string(),
            "query string is longer than 3136 bytes"
        );
        for limit in ["0", "201", "x"] {
            assert!(parse(&format!("limit={limit}")).is_err(), "{limit}");
        }
    }

    #[test]
    fn a_page_of_sites() {
        let parse = |query: &str| SiteQuery::parse(Some(query));
        let first = SiteQuery {
            after: 0,
            limit: 50,
            hosting: None,
        };
        assert_eq!(SiteQuery::parse(None), Ok(first));
        assert_eq!(
            parse("after=7&limit=200"),
            Ok(SiteQuery {
                after: 7,
                limit: 200,
                hosting: None,
            })
        );
        for (value, hosting) in [
            ("allowed", HostingFilter::Allowed),
            ("lost", HostingFilter::Lost),
        ] {
            assert_eq!(
                parse(&format!("hosting={value}")),
                Ok(SiteQuery {
                    hosting: Some(hosting),
                    ..first
                })
            );
        }
        for value in ["", "Lost", "true"] {
            assert_eq!(
                parse(&format!("hosting={value}")).unwrap_err().to_string(),
                "parameter \"hosting\" must be allowed or lost",
                "{value}"
            );
        }
        for after in ["", "-1", "+1", "x", "9223372036854775808"] {
            assert_eq!(
                parse(&format!("after={after}")).unwrap_err().to_string(),
                "parameter \"after\" must be the id a page continues after",
                "{after}"
            );
        }
        for limit in ["0", "201"] {
            assert!(parse(&format!("limit={limit}")).is_err(), "{limit}");
        }
        assert_eq!(
            parse("owner=alice"),
            Err(ListQueryError::Unknown("owner".to_owned()))
        );
    }
}
