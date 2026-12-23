//! Property tests of the query of the audit log (A-09, ADR 0035).

use proptest::prelude::*;
use stuffcloud_core::api_token::{MAX_TIMESTAMP_MS, format_timestamp};
use stuffcloud_core::audit::{AuditActor, AuditCategory, AuditQuery, MAX_FILTER_LEN};
use stuffcloud_core::list_query::MAX_PAGE;
use stuffcloud_core::query::MAX_QUERY_LEN;

fn escaped(text: &str) -> String {
    let bytes: Vec<String> = text.bytes().map(|byte| format!("%{byte:02x}")).collect();
    bytes.concat()
}

fn whole_seconds() -> impl Strategy<Value = Option<i64>> {
    proptest::option::of(
        (0..=MAX_TIMESTAMP_MS / 1000).prop_map(|seconds| seconds.saturating_mul(1000)),
    )
}

proptest! {
    /// Whatever a client sends, an accepted query is within the bounds.
    #[test]
    fn an_accepted_query_is_bounded(
        text in "(actor|action|kind|key|category|from|until|after|limit|x)?=?[a-zA-Z0-9%+&=:/.-]{0,40}",
    ) {
        if let Ok(query) = AuditQuery::parse(Some(&text)) {
            prop_assert!(text.len() <= MAX_QUERY_LEN);
            prop_assert!((1..=MAX_PAGE).contains(&query.limit));
            prop_assert!(query.after.is_none_or(|id| id >= 0));
            for text in [query.action, query.kind, query.key].into_iter().flatten() {
                prop_assert!((1..=MAX_FILTER_LEN).contains(&text.len()));
                prop_assert!(!text.chars().any(char::is_control));
            }
        }
    }

    /// Every query survives being written out with escapes and read again, in any order.
    #[test]
    fn a_query_reads_back(
        actor in proptest::option::of("(none|user:[0-9]{1,3}(/session)?|b\u{e4}%&=+)"),
        action in proptest::option::of("[a-z._]{1,20}"),
        key in proptest::option::of("[a-z0-9%&=+ -]{1,20}"),
        category in proptest::option::of(proptest::sample::select(AuditCategory::ALL.to_vec())),
        from in whole_seconds(),
        until in whole_seconds(),
        after in proptest::option::of(0..=i64::MAX),
        limit in 1..=MAX_PAGE,
        reversed in any::<bool>(),
    ) {
        let time = |millis: i64| format_timestamp(millis).unwrap_or_default();
        let mut pairs = vec![format!("limit={limit}")];
        pairs.extend(actor.as_ref().map(|text| format!("actor={}", escaped(text))));
        pairs.extend(action.as_ref().map(|text| format!("action={text}")));
        pairs.extend(key.as_ref().map(|text| format!("key={}", escaped(text))));
        pairs.extend(category.map(|category| format!("category={}", category.as_str())));
        pairs.extend(from.map(|millis| format!("from={}", time(millis))));
        pairs.extend(until.map(|millis| format!("until={}", escaped(&time(millis)))));
        pairs.extend(after.map(|id| format!("after={id}")));
        if reversed {
            pairs.reverse();
        }
        let expected = AuditQuery {
            actor: actor.map(|text| match text.as_str() {
                "none" => AuditActor::Nobody,
                _ => AuditActor::Named(text),
            }),
            action,
            kind: None,
            key,
            category,
            from,
            until,
            after,
            limit,
        };
        prop_assert_eq!(AuditQuery::parse(Some(&pairs.join("&"))), Ok(expected));
    }
}
