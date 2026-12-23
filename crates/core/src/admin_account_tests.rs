use super::*;
use crate::body::{BodyError, parse_writable};

fn parse(query: &str) -> Result<AccountQuery, AccountQueryError> {
    AccountQuery::parse(Some(query))
}

#[test]
fn states_have_names() {
    for state in AccountState::ALL {
        assert_eq!(AccountState::parse(state.as_str()), Ok(state));
        assert_eq!(
            serde_json::to_string(&state).unwrap(),
            format!("\"{}\"", state.as_str())
        );
    }
    assert_eq!(AccountState::Active.as_str(), "active");
    assert_eq!(AccountState::Disabled.as_str(), "disabled");
    assert_eq!(
        AccountState::parse("Active"),
        Err(UnknownName("Active".to_owned()))
    );
}

#[test]
fn the_document_is_role_and_state() {
    let parsed: AdminAccountSpec =
        parse_writable(br#"{"role":"moderator","state":"disabled","meta":{"id":1}}"#).unwrap();
    assert_eq!(
        parsed,
        AdminAccountSpec {
            role: Role::Moderator,
            state: AccountState::Disabled
        }
    );
    assert_eq!(
        serde_json::to_string(&parsed).unwrap(),
        r#"{"role":"moderator","state":"disabled"}"#
    );
    assert_eq!(AdminAccountSpec::FIELDS, ["role", "state"]);
    assert!(parsed.validate().is_empty());
    for bad in [
        r#"{"role":"admin"}"#,
        r#"{"state":"active"}"#,
        r#"{"role":"root","state":"active"}"#,
        r#"{"role":"user","state":"gone"}"#,
        r#"{"role":"user","state":"active","email":"a@example.com"}"#,
    ] {
        assert!(
            matches!(
                parse_writable::<AdminAccountSpec>(bad.as_bytes()),
                Err(BodyError::Invalid(_))
            ),
            "{bad}"
        );
    }
}

#[test]
fn a_usable_admin_is_an_active_admin_with_a_password() {
    for role in Role::ALL {
        for state in AccountState::ALL {
            for has_password in [false, true] {
                assert_eq!(
                    AdminAccountSpec { role, state }.is_usable_admin(has_password),
                    (role, state, has_password) == (Role::Admin, AccountState::Active, true),
                    "{role:?} {state:?} {has_password}"
                );
            }
        }
    }
}

#[test]
fn only_the_loss_of_the_last_usable_admin_is_refused() {
    assert!(takes_the_last_admin(true, false, false));
    assert!(!takes_the_last_admin(true, false, true), "another is left");
    assert!(!takes_the_last_admin(true, true, false), "it stays one");
    assert!(!takes_the_last_admin(false, false, false), "it was none");
    assert!(!takes_the_last_admin(false, true, false), "it becomes one");
}

#[test]
fn without_parameters_the_list_is_the_first_page_of_all() {
    let first = AccountQuery {
        search: None,
        role: None,
        state: None,
        after: None,
        limit: 50,
    };
    assert_eq!(AccountQuery::parse(None), Ok(first.clone()));
    assert_eq!(parse(""), Ok(first.clone()));
    assert_eq!(parse("&&"), Ok(first.clone()));
    assert_eq!(parse("search="), Ok(first.clone()));
    assert_eq!(parse("search"), Ok(first.clone()));
    assert_eq!(parse("search=+%20"), Ok(first));
}

#[test]
fn every_parameter_is_read() {
    assert_eq!(
        parse("search=%41lice%40&role=admin&state=disabled&after=bob&limit=7"),
        Ok(AccountQuery {
            search: Some("alice@".to_owned()),
            role: Some(Role::Admin),
            state: Some(AccountState::Disabled),
            after: Some("bob".to_owned()),
            limit: 7,
        })
    );
    assert_eq!(
        parse("search=+a+b%2B%25_*+").unwrap().search.as_deref(),
        Some("a b+%_*"),
        "nothing in a search is a pattern"
    );
    assert_eq!(
        parse("search=%C3%A4%c3%b6").unwrap().search.as_deref(),
        Some("\u{e4}\u{f6}")
    );
}

#[test]
fn limits_of_the_values() {
    let long = "a".repeat(MAX_SEARCH_LEN);
    assert_eq!(MAX_SEARCH_LEN, 254);
    assert_eq!(parse(&format!("search={long}")).unwrap().search, Some(long));
    assert_eq!(
        parse(&format!("search={}", "a".repeat(255))),
        Err(AccountQueryError::Invalid("search"))
    );
    let key = "k".repeat(64);
    assert_eq!(parse(&format!("after={key}")).unwrap().after, Some(key));
    assert_eq!(
        parse(&format!("after={}", "k".repeat(65))),
        Err(AccountQueryError::Invalid("after"))
    );
    for (limit, expected) in [("1", 1), ("200", 200), ("007", 7)] {
        assert_eq!(parse(&format!("limit={limit}")).unwrap().limit, expected);
    }
    for limit in ["0", "201", "", "-1", "%2B5", "5.0", "65536", "ten"] {
        assert_eq!(
            parse(&format!("limit={limit}")),
            Err(AccountQueryError::Invalid("limit")),
            "{limit:?}"
        );
    }
    for query in ["role=", "role=Admin", "role=root"] {
        assert_eq!(parse(query), Err(AccountQueryError::Invalid("role")));
    }
    for query in ["state", "state=locked"] {
        assert_eq!(parse(query), Err(AccountQueryError::Invalid("state")));
    }
    assert_eq!(
        parse("search=a%00b"),
        Err(AccountQueryError::Invalid("search"))
    );
    assert_eq!(parse("after=%0a"), Err(AccountQueryError::Invalid("after")));
}

#[test]
fn the_whole_query_is_bounded() {
    let at_the_bound = "&".repeat(MAX_QUERY_LEN);
    assert_eq!(parse(&at_the_bound), Ok(AccountQuery::default()));
    assert_eq!(
        parse(&format!("{at_the_bound}&")),
        Err(AccountQueryError::TooLong)
    );
}

#[test]
fn unknown_repeated_and_broken_parameters_are_refused() {
    for (query, name) in [
        ("q=a", "q"),
        ("Search=a", "Search"),
        ("role=admin&dry_run=true", "dry_run"),
        ("sear%63h=a", "sear%63h"),
        ("=a", ""),
    ] {
        assert_eq!(
            parse(query),
            Err(AccountQueryError::Unknown(name.to_owned())),
            "{query}"
        );
    }
    for name in NAMES {
        let value = match name {
            "role" => "user",
            "state" => "active",
            _ => "1",
        };
        assert_eq!(
            parse(&format!("{name}={value}&{name}={value}")),
            Err(AccountQueryError::Repeated(name))
        );
    }
    for broken in ["%", "%4", "%zz", "%4g", "%g4", "%ff", "%c3", "a%"] {
        assert_eq!(
            parse(&format!("search={broken}")),
            Err(AccountQueryError::BrokenEscape("search")),
            "{broken}"
        );
    }
    let mut query = AccountQuery::default();
    assert_eq!(
        query.set("nope", "x"),
        Err(AccountQueryError::Unknown("nope".to_owned()))
    );
    assert_eq!(query, AccountQuery::default());
}

#[test]
fn messages_say_what_is_wrong() {
    for (error, message) in [
        (
            AccountQueryError::TooLong,
            "query string is longer than 1024 bytes",
        ),
        (
            AccountQueryError::Unknown("q\n".to_owned()),
            "unknown query parameter \"q\\n\"",
        ),
        (
            AccountQueryError::Repeated("role"),
            "query parameter \"role\" is given more than once",
        ),
        (
            AccountQueryError::BrokenEscape("search"),
            "query parameter \"search\" is not valid percent-encoded UTF-8",
        ),
        (
            AccountQueryError::Invalid("search"),
            "parameter \"search\" must be at most 254 bytes without control characters",
        ),
        (
            AccountQueryError::Invalid("role"),
            "parameter \"role\" must be user, moderator or admin",
        ),
        (
            AccountQueryError::Invalid("state"),
            "parameter \"state\" must be active or disabled",
        ),
        (
            AccountQueryError::Invalid("after"),
            "parameter \"after\" must be the login name a page continues after",
        ),
        (
            AccountQueryError::Invalid("limit"),
            "parameter \"limit\" must be a number from 1 to 200",
        ),
    ] {
        assert_eq!(error.to_string(), message);
    }
    let long = parse(&"x".repeat(500)).unwrap_err().to_string();
    assert!(long.len() < 100, "{long}");
}
