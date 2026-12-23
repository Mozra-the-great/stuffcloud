use super::*;
use crate::account::MAX_INVITATION_HOURS;

fn parse(query: &str) -> Result<AuditQuery, ListQueryError> {
    AuditQuery::parse(Some(query))
}

fn invalid(name: &str) -> ListQueryError {
    ListQueryError::Invalid(find(&PARAMETERS, name).unwrap())
}

#[test]
fn a_row_is_kept_for_a_year_and_longer_than_an_invitation_lives() {
    assert_eq!(DEFAULT_RETENTION_DAYS, 365);
    assert_eq!((MIN_RETENTION_DAYS, MAX_RETENTION_DAYS), (90, 3650));
    assert!(MIN_RETENTION_DAYS * 24 > i64::from(MAX_INVITATION_HOURS));
}

#[test]
fn without_parameters_it_is_the_first_page_of_all() {
    let first = AuditQuery {
        actor: None,
        action: None,
        kind: None,
        key: None,
        category: None,
        from: None,
        until: None,
        after: None,
        limit: 50,
    };
    assert_eq!(AuditQuery::parse(None), Ok(first.clone()));
    assert_eq!(parse(""), Ok(first));
}

#[test]
fn every_parameter_is_read() {
    assert_eq!(
        parse(
            "actor=user%3A7&action=user.disabled&kind=user&key=9&category=security\
             &from=1970-01-01T00:00:01Z&until=1970-01-01T00%3A00%3A02Z&after=12&limit=7"
        ),
        Ok(AuditQuery {
            actor: Some(AuditActor::Named("user:7".to_owned())),
            action: Some("user.disabled".to_owned()),
            kind: Some("user".to_owned()),
            key: Some("9".to_owned()),
            category: Some(AuditCategory::Security),
            from: Some(1000),
            until: Some(2000),
            after: Some(12),
            limit: 7,
        })
    );
    assert_eq!(parse("actor=none").unwrap().actor, Some(AuditActor::Nobody));
    assert_eq!(
        parse("category=resource").unwrap().category,
        Some(AuditCategory::Resource)
    );
}

#[test]
fn the_values_have_limits() {
    let longest = "a".repeat(256);
    for name in ["actor", "action", "kind", "key"] {
        assert!(parse(&format!("{name}={longest}")).is_ok(), "{name}");
        for refused in [format!("{longest}a"), String::new(), "a%0ab".to_owned()] {
            assert_eq!(
                parse(&format!("{name}={refused}")),
                Err(invalid(name)),
                "{name}"
            );
        }
    }
    for name in ["from", "until"] {
        for refused in ["", "1", "2026-01-31", "2026-02-30T00:00:00Z"] {
            assert_eq!(parse(&format!("{name}={refused}")), Err(invalid(name)));
        }
    }
    assert_eq!(
        parse("after=9223372036854775807").unwrap().after,
        Some(i64::MAX)
    );
    for refused in ["", "-1", "%2B1", "1.0", "x", "9223372036854775808"] {
        assert_eq!(parse(&format!("after={refused}")), Err(invalid("after")));
    }
    for refused in ["0", "201", ""] {
        assert_eq!(parse(&format!("limit={refused}")), Err(invalid("limit")));
    }
    for refused in ["", "Security", "all"] {
        assert_eq!(
            parse(&format!("category={refused}")),
            Err(invalid("category"))
        );
    }
}

#[test]
fn a_parameter_is_known_and_given_once() {
    assert_eq!(
        parse("before=1"),
        Err(ListQueryError::Unknown("before".to_owned()))
    );
    for Parameter { name, .. } in PARAMETERS {
        let value = match name {
            "category" => "security",
            "from" | "until" => "2026-01-31T00:00:00Z",
            _ => "1",
        };
        assert_eq!(
            parse(&format!("{name}={value}&{name}={value}")),
            Err(ListQueryError::Repeated(name))
        );
    }
}

#[test]
fn messages_say_what_is_wrong() {
    let names = "must be 1 to 256 bytes without control characters";
    let times = "must be a time in UTC such as 2026-01-31T00:00:00Z";
    for (name, rule) in [
        ("actor", names),
        ("action", names),
        ("kind", names),
        ("key", names),
        ("category", "must be resource or security"),
        ("from", times),
        ("until", times),
        ("after", "must be the id of the row a page continues after"),
        ("limit", "must be a number from 1 to 200"),
    ] {
        assert_eq!(
            invalid(name).to_string(),
            format!("parameter \"{name}\" {rule}")
        );
    }
}
