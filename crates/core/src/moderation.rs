//! What a moderator sends about reported and blocked sites (H-11, #55, ADR 0082 and 0084): the query of the queue, the answer to a report, the
//! block of a site, and the ban of its owner.

use serde::{Deserialize, Serialize};

use crate::blocklist::{MAX_REASON_CHARS, words};
use crate::body::{Action, Rule, Writable};
use crate::field::{FieldError, FieldErrorCode, JsonPointer};
use crate::list_query::{DEFAULT_PAGE, ListQueryError, PAGE_RULE, Parameter, find, page, read};
use crate::session::Role;

/// The longest note of a moderator, in characters.
pub const MAX_HANDLING_NOTE_CHARS: usize = MAX_REASON_CHARS;

/// The longest message to the owner of a site, in characters.
pub const MAX_MESSAGE_CHARS: usize = 500;

/// The longest appeal of the owner of a blocked site, in characters.
pub const MAX_APPEAL_CHARS: usize = 1_000;

/// Which reports to list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CaseState {
    /// Those that wait for somebody, the oldest first.
    #[default]
    Open,
    /// Those that somebody has dealt with, the newest first.
    Handled,
}

/// The query string of the queue.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CaseQuery {
    /// Open or handled ones.
    pub state: CaseState,
    /// Continue after the one with this id, which need not exist any more.
    pub after: Option<i64>,
    /// Most of them to return, 1 to [`crate::list_query::MAX_PAGE`].
    pub limit: u16,
}

impl Default for CaseQuery {
    fn default() -> Self {
        Self {
            state: CaseState::Open,
            after: None,
            limit: DEFAULT_PAGE,
        }
    }
}

const AFTER: Parameter = Parameter::new("after", "the id a page continues after");
const LIMIT: Parameter = Parameter::new("limit", PAGE_RULE);

/// The parameters of the queue; the command line takes the same as options.
pub const CASE_PARAMETERS: [Parameter; 3] =
    [Parameter::new("state", "open or handled"), AFTER, LIMIT];

/// Those of the list of blocked sites.
pub const BLOCK_PARAMETERS: [Parameter; 3] =
    [Parameter::new("appealed", "true or false"), AFTER, LIMIT];

/// An id: digits only.
pub(crate) fn id(value: &str) -> Option<i64> {
    let digits = value.bytes().all(|byte| byte.is_ascii_digit());
    value.parse().ok().filter(|_id| digits)
}

impl CaseQuery {
    /// Sets the parameter `name` to the decoded `value`, for the query string and for the options of the command line.
    ///
    /// # Errors
    ///
    /// [`ListQueryError::Unknown`] and [`ListQueryError::Invalid`].
    pub fn set(&mut self, name: &str, value: &str) -> Result<(), ListQueryError> {
        let known = find(&CASE_PARAMETERS, name)?;
        let invalid = ListQueryError::Invalid(known);
        match known.name {
            "state" => {
                self.state = match value {
                    "open" => CaseState::Open,
                    "handled" => CaseState::Handled,
                    _ => return Err(invalid),
                }
            }
            "after" => self.after = Some(id(value).ok_or(invalid)?),
            _ => self.limit = page(value).ok_or(invalid)?,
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
        read(query, &CASE_PARAMETERS, |name, value| {
            parsed.set(name, value)
        })?;
        Ok(parsed)
    }
}

/// The query string of the list of blocked sites, by id.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BlockQuery {
    /// Only those whose owner has sent an appeal, or has not.
    pub appealed: Option<bool>,
    /// Continue after the site with this id, which need not be blocked any more.
    pub after: i64,
    /// Most of them to return, 1 to [`crate::list_query::MAX_PAGE`].
    pub limit: u16,
}

impl Default for BlockQuery {
    fn default() -> Self {
        Self {
            appealed: None,
            after: 0,
            limit: DEFAULT_PAGE,
        }
    }
}

impl BlockQuery {
    /// Sets the parameter `name` to the decoded `value`, for the query string and for the options of the command line.
    ///
    /// # Errors
    ///
    /// [`ListQueryError::Unknown`] and [`ListQueryError::Invalid`].
    pub fn set(&mut self, name: &str, value: &str) -> Result<(), ListQueryError> {
        let known = find(&BLOCK_PARAMETERS, name)?;
        let invalid = ListQueryError::Invalid(known);
        match known.name {
            "appealed" => self.appealed = Some(value.parse().map_err(|_other| invalid)?),
            "after" => self.after = id(value).ok_or(invalid)?,
            _ => self.limit = page(value).ok_or(invalid)?,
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
        read(query, &BLOCK_PARAMETERS, |name, value| {
            parsed.set(name, value)
        })?;
        Ok(parsed)
    }
}

/// What holds for `block_content` when a request does not have it.
const fn yes() -> bool {
    true
}

/// `POST /api/v1/admin/reports/{id}/handle`: what came of the reports about a site.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(deny_unknown_fields)]
pub struct HandleReportRequest {
    /// `true`: the site is blocked. It goes offline, and nothing that its owner does brings it back until a moderator releases it. When it is
    /// deleted already, its name stays held for nobody. `false`: nothing happens to it.
    pub take_down: bool,
    /// Why, for the other moderators. The owner of the site does not see it. Required with `delete_site`.
    #[serde(default)]
    #[cfg_attr(
        feature = "openapi",
        schema(example = "It copies the login page of a bank.")
    )]
    pub note: String,
    /// With `take_down`: whether the content of the site goes on the blocklist, so nobody can publish it again under another name.
    /// It does when this is absent.
    #[serde(default = "yes")]
    pub block_content: bool,
    /// With `take_down`: what the owner of the site reads next to it. Empty: only that it is blocked.
    #[serde(default)]
    #[cfg_attr(
        feature = "openapi",
        schema(example = "This page asks for passwords of another service.")
    )]
    pub owner_message: String,
    /// With `take_down`: the site is deleted with all its files. That cannot be undone, and its name stays held for nobody.
    #[serde(default)]
    pub delete_site: bool,
}

fn wrong(field: &str, message: &str) -> FieldError {
    FieldError::new(
        JsonPointer::root().key(field),
        FieldErrorCode::InvalidValue,
        message,
    )
}

impl Action for HandleReportRequest {
    const REQUIRED: &'static [&'static str] = &["take_down"];
    const OPTIONAL: &'static [&'static str] =
        &["note", "block_content", "owner_message", "delete_site"];

    fn validate(&self) -> Vec<FieldError> {
        let mut errors = words(
            "note",
            &self.note,
            MAX_HANDLING_NOTE_CHARS,
            self.delete_site,
        );
        errors.extend(words(
            "owner_message",
            &self.owner_message,
            MAX_MESSAGE_CHARS,
            false,
        ));
        if self.delete_site && !self.take_down {
            errors.push(wrong(
                "delete_site",
                "only a site that is taken down is deleted",
            ));
        }
        if !self.owner_message.is_empty() && (self.delete_site || !self.take_down) {
            errors.push(wrong(
                "owner_message",
                "the owner reads this next to a blocked site, so it needs one that is taken down and not deleted",
            ));
        }
        errors
    }
}

/// The block of a site (`PUT /api/v1/admin/site-blocks/{site}`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(deny_unknown_fields)]
pub struct SiteBlock {
    /// Why, for the other moderators. The owner of the site does not see it.
    #[cfg_attr(
        feature = "openapi",
        schema(example = "It copies the login page of a bank.")
    )]
    pub note: String,
    /// What the owner of the site reads next to it. Empty: only that it is blocked.
    #[cfg_attr(
        feature = "openapi",
        schema(example = "This page asks for passwords of another service.")
    )]
    pub message: String,
    /// What moderators note about an appeal: how it was decided, or what came by another way than the app. The owner of the site does not see it.
    #[cfg_attr(feature = "openapi", schema(example = ""))]
    pub appeal_note: String,
    /// Whether the content of the site is on the blocklist, so nobody can publish it again.
    pub block_content: bool,
}

impl Writable for SiteBlock {
    const FIELDS: &'static [&'static str] = &["note", "message", "appeal_note", "block_content"];
    const RULES: &'static [Rule<Self>] = &[
        |block| words("note", &block.note, MAX_HANDLING_NOTE_CHARS, true),
        |block| words("message", &block.message, MAX_MESSAGE_CHARS, false),
        |block| {
            words(
                "appeal_note",
                &block.appeal_note,
                MAX_HANDLING_NOTE_CHARS,
                false,
            )
        },
    ];
}

/// `POST /api/v1/sites/{domain}/{name}/appeal`: what the owner of a blocked site says to the moderators. Once for each block.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(deny_unknown_fields)]
pub struct AppealRequest {
    /// Why the block is wrong, for the moderators.
    #[cfg_attr(
        feature = "openapi",
        schema(example = "This is my own login page, for the club.")
    )]
    pub text: String,
}

impl Action for AppealRequest {
    const REQUIRED: &'static [&'static str] = &["text"];
    const OPTIONAL: &'static [&'static str] = &[];
    const RULES: &'static [Rule<Self>] = &[
        |request| words("text", &request.text, MAX_APPEAL_CHARS, false),
        |request| {
            if request.text.trim().is_empty() {
                vec![wrong("text", "say why the block is wrong")]
            } else {
                Vec::new()
            }
        },
    ];
}

/// `POST /api/v1/admin/reports/{id}/ban-owner`: the account of the owner is disabled.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(deny_unknown_fields)]
pub struct BanOwnerRequest {
    /// Why, for the other moderators. It is kept with the reports.
    #[cfg_attr(feature = "openapi", schema(example = "The third phishing page."))]
    pub reason: String,
}

impl Action for BanOwnerRequest {
    const REQUIRED: &'static [&'static str] = &["reason"];
    const OPTIONAL: &'static [&'static str] = &[];
    const RULES: &'static [Rule<Self>] =
        &[|request| words("reason", &request.reason, MAX_HANDLING_NOTE_CHARS, true)];
}

/// Whether somebody with the role `actor` may ban an account with the role `owner`: an admin anybody, a moderator only ordinary users. So no
/// moderator gets another one, or an admin, out of the way.
#[must_use]
pub const fn may_ban(actor: Role, owner: Role) -> bool {
    match actor {
        Role::Admin => true,
        Role::Moderator => matches!(owner, Role::User),
        Role::User => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_query_of_the_queue() {
        let first = CaseQuery {
            state: CaseState::Open,
            after: None,
            limit: 50,
        };
        assert_eq!(CaseQuery::parse(None), Ok(first));
        assert_eq!(CaseQuery::parse(Some("state=open")), Ok(first));
        assert_eq!(
            CaseQuery::parse(Some("state=handled&after=7&limit=200")),
            Ok(CaseQuery {
                state: CaseState::Handled,
                after: Some(7),
                limit: 200,
            })
        );
        for (query, message) in [
            ("state=", "parameter \"state\" must be open or handled"),
            ("state=Open", "parameter \"state\" must be open or handled"),
            (
                "after=",
                "parameter \"after\" must be the id a page continues after",
            ),
            (
                "after=-1",
                "parameter \"after\" must be the id a page continues after",
            ),
            (
                "after=+1",
                "parameter \"after\" must be the id a page continues after",
            ),
        ] {
            let error = CaseQuery::parse(Some(query)).unwrap_err();
            assert_eq!(error.to_string(), message, "{query}");
        }
        assert!(CaseQuery::parse(Some("limit=0")).is_err());
        assert!(CaseQuery::parse(Some("limit=201")).is_err());
        assert!(CaseQuery::parse(Some("host=a")).is_err());
    }

    #[test]
    fn the_query_of_the_blocked_sites() {
        let first = BlockQuery {
            appealed: None,
            after: 0,
            limit: 50,
        };
        assert_eq!(BlockQuery::parse(None), Ok(first));
        assert_eq!(
            BlockQuery::parse(Some("after=7&limit=1")),
            Ok(BlockQuery {
                appealed: None,
                after: 7,
                limit: 1
            })
        );
        for appealed in [true, false] {
            let query = BlockQuery::parse(Some(&format!("appealed={appealed}")));
            assert_eq!(query.unwrap().appealed, Some(appealed));
        }
        for (query, message) in [
            (
                "after=x",
                "parameter \"after\" must be the id a page continues after",
            ),
            (
                "limit=0",
                "parameter \"limit\" must be a number from 1 to 200",
            ),
            (
                "appealed=yes",
                "parameter \"appealed\" must be true or false",
            ),
        ] {
            let error = BlockQuery::parse(Some(query)).unwrap_err();
            assert_eq!(error.to_string(), message, "{query}");
        }
        assert!(BlockQuery::parse(Some("state=open")).is_err());
    }

    fn request(body: &str) -> Result<HandleReportRequest, crate::body::BodyError> {
        crate::body::parse_action(body.as_bytes())
    }

    fn errors(body: &str) -> Vec<(String, String)> {
        let Err(crate::body::BodyError::Invalid(errors)) = request(body) else {
            panic!("{body} is fine");
        };
        errors
            .into_iter()
            .map(|error| (error.pointer.to_string(), error.detail))
            .collect()
    }

    #[test]
    fn a_text_of_a_moderator_shows_all_that_is_in_it() {
        for (field, most) in [("note", 1_000), ("owner_message", 500)] {
            let body =
                |text: &str| serde_json::json!({ "take_down": true, field: text }).to_string();
            for fine in ["", "a\nb", &"\u{e4}".repeat(most)] {
                assert!(request(&body(fine)).is_ok(), "{field}");
            }
            for (text, message) in [
                (
                    "a".repeat(most + 1),
                    format!("this has at most {most} characters"),
                ),
                (
                    "a\u{202e}b".to_owned(),
                    "this has no characters that do not show".to_owned(),
                ),
                (
                    "a\tb".to_owned(),
                    "this has no characters that do not show".to_owned(),
                ),
            ] {
                assert_eq!(errors(&body(&text)), [(format!("/{field}"), message)]);
            }
        }
    }

    #[test]
    fn two_clicks_block_the_site_and_its_content() {
        assert_eq!(
            request(r#"{"take_down":true}"#).unwrap(),
            HandleReportRequest {
                take_down: true,
                note: String::new(),
                block_content: true,
                owner_message: String::new(),
                delete_site: false,
            }
        );
        let less = request(r#"{"take_down":false,"note":"a","block_content":false}"#).unwrap();
        assert_eq!((less.note.as_str(), less.block_content), ("a", false));
        assert!(request(r#"{"note":"a"}"#).is_err());
        assert!(request(r#"{"take_down":true,"ban":true}"#).is_err());
    }

    #[test]
    fn what_does_not_go_together() {
        assert!(request(r#"{"take_down":true,"delete_site":true,"note":"a"}"#).is_ok());
        assert!(request(r#"{"take_down":true,"owner_message":"a"}"#).is_ok());
        let why = "say why, for the other moderators";
        let only = "only a site that is taken down is deleted";
        let next = "the owner reads this next to a blocked site, so it needs one that is taken down and not deleted";
        for (body, expected) in [
            (
                r#"{"take_down":true,"delete_site":true}"#,
                vec![("/note", why)],
            ),
            (
                r#"{"take_down":true,"delete_site":true,"note":" \n"}"#,
                vec![("/note", why)],
            ),
            (
                r#"{"take_down":false,"delete_site":true,"note":"a"}"#,
                vec![("/delete_site", only)],
            ),
            (
                r#"{"take_down":false,"owner_message":"a"}"#,
                vec![("/owner_message", next)],
            ),
            (
                r#"{"take_down":true,"delete_site":true,"note":"a","owner_message":"a"}"#,
                vec![("/owner_message", next)],
            ),
        ] {
            let expected: Vec<(String, String)> = expected
                .into_iter()
                .map(|(field, message)| (field.to_owned(), message.to_owned()))
                .collect();
            assert_eq!(errors(body), expected, "{body}");
        }
    }

    #[test]
    fn a_block_says_why() {
        let block = |note: &str, message: &str, appeal: &str| {
            SiteBlock {
                note: note.to_owned(),
                message: message.to_owned(),
                appeal_note: appeal.to_owned(),
                block_content: false,
            }
            .validate()
            .into_iter()
            .map(|error| error.pointer.to_string())
            .collect::<Vec<_>>()
        };
        assert_eq!(block("a", "", ""), Vec::<String>::new());
        let most = "a".repeat(1_000);
        assert_eq!(block(&most, &"a".repeat(500), &most), Vec::<String>::new());
        assert_eq!(block("", "", ""), ["/note"]);
        let more = "a".repeat(1_001);
        assert_eq!(
            block(&more, &"a".repeat(501), &more),
            ["/note", "/message", "/appeal_note"]
        );
        assert_eq!(SiteBlock::FIELDS.len(), 4);
    }

    #[test]
    fn an_appeal_says_something() {
        let appeal = |text: &str| {
            let text = text.to_owned();
            AppealRequest { text }.validate()
        };
        assert_eq!(appeal(&"\u{e4}".repeat(1_000)), []);
        assert_eq!(appeal(&"a".repeat(1_001)).len(), 1);
        assert_eq!(appeal("a\u{202e}b").len(), 1);
        for empty in ["", " \n"] {
            let errors = appeal(empty);
            assert_eq!(errors.len(), 1);
            assert_eq!(errors[0].detail, "say why the block is wrong");
            assert_eq!(errors[0].pointer.to_string(), "/text");
        }
    }

    #[test]
    fn a_ban_says_why() {
        let ban = |reason: &str| {
            let body = serde_json::json!({ "reason": reason }).to_string();
            crate::body::parse_action::<BanOwnerRequest>(body.as_bytes()).is_ok()
        };
        assert!(ban("a") && ban(&"a".repeat(1_000)));
        assert!(!ban("") && !ban(" ") && !ban(&"a".repeat(1_001)));
    }

    #[test]
    fn a_moderator_bans_users_only() {
        for actor in Role::ALL {
            for owner in Role::ALL {
                let expected =
                    actor == Role::Admin || (actor == Role::Moderator && owner == Role::User);
                assert_eq!(may_ban(actor, owner), expected, "{actor:?} {owner:?}");
            }
        }
    }
}
