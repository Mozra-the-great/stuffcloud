//! Tests of [`crate::audit_log`].

use proptest::prelude::*;
use stuffcloud_core::audit::AuditCategory;

use super::*;

fn db() -> (tempfile::TempDir, Database) {
    let dir = tempfile::tempdir().unwrap();
    let db = Database::open(&dir.path().join("audit.sqlite3")).unwrap();
    let _ = db.migrate().unwrap();
    (dir, db)
}

/// Adds a row: time, actor, action, kind, key, category.
fn add(db: &Database, row: (i64, Option<&str>, &str, &str, &str, &str)) {
    let _rows = db
        .lock()
        .unwrap()
        .execute(
            "INSERT INTO audit_log (at, actor, action, kind, key, category)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![row.0, row.1, row.2, row.3, row.4, row.5],
        )
        .unwrap();
}

fn query(text: &str) -> AuditQuery {
    AuditQuery::parse(Some(text)).unwrap()
}

fn ids(db: &Database, text: &str) -> Vec<i64> {
    db.audit_page(&query(text))
        .unwrap()
        .entries
        .iter()
        .map(|entry| entry.id)
        .collect()
}

fn sample() -> (tempfile::TempDir, Database) {
    let (dir, db) = db();
    for row in [
        (
            1000,
            Some("bootstrap"),
            "created",
            "settings",
            "signup",
            "resource",
        ),
        (
            2000,
            Some("user:1"),
            "session.created",
            "session",
            "5",
            "security",
        ),
        (
            3000,
            Some("user:1/session"),
            "updated",
            "settings",
            "signup",
            "resource",
        ),
        (
            4000,
            Some("user:1/token:3"),
            "invitation.created",
            "invitation",
            "5",
            "security",
        ),
        (
            5000,
            Some("user:10/session"),
            "updated",
            "settings",
            "tokens",
            "resource",
        ),
        (6000, None, "user.disabled", "user", "1", "security"),
    ] {
        add(&db, row);
    }
    (dir, db)
}

#[test]
fn the_filters_choose_the_rows_newest_first() {
    let (_dir, db) = sample();
    for (text, expected) in [
        ("", vec![6, 5, 4, 3, 2, 1]),
        ("actor=user:1", vec![4, 3, 2]),
        ("actor=user:1/token:3", vec![4]),
        ("actor=user:10", vec![5]),
        ("actor=user", vec![]),
        ("actor=none", vec![6]),
        ("actor=bootstrap", vec![1]),
        ("action=updated", vec![5, 3]),
        ("action=UPDATED", vec![]),
        ("kind=settings", vec![5, 3, 1]),
        ("kind=settings&key=signup", vec![3, 1]),
        ("key=5", vec![4, 2]),
        ("category=security", vec![6, 4, 2]),
        ("category=resource&actor=user:1", vec![3]),
        ("from=1970-01-01T00:00:05Z", vec![6, 5]),
        ("until=1970-01-01T00:00:02Z", vec![1]),
        (
            "from=1970-01-01T00:00:02Z&until=1970-01-01T00:00:04Z",
            vec![3, 2],
        ),
        ("after=3", vec![2, 1]),
        ("after=1", vec![]),
        ("after=99&limit=1", vec![6]),
    ] {
        assert_eq!(ids(&db, text), expected, "{text}");
    }
}

#[test]
fn a_page_ends_exactly_where_the_rows_do() {
    let (_dir, db) = sample();
    for (limit, next) in [(5, Some(2)), (6, None), (7, None)] {
        let page = db.audit_page(&query(&format!("limit={limit}"))).unwrap();
        assert_eq!(page.next, next, "{limit}");
        assert_eq!(page.entries.len(), limit.min(6));
    }
    let empty = db.audit_page(&query("key=nothing")).unwrap();
    assert_eq!((empty.entries.len(), empty.next), (0, None));
}

/// The columns arrive where they belong, the changed values too.
#[test]
fn a_row_is_read_whole() {
    let (_dir, db) = db();
    let _rows = db
        .lock()
        .unwrap()
        .execute(
            "INSERT INTO audit_log (at, actor, action, kind, key, category, before, after)
             VALUES (7, 'user:1/session', 'user.role_changed', 'user', '2', 'security', 'user', 'admin')",
            [],
        )
        .unwrap();
    let page = db.audit_page(&AuditQuery::default()).unwrap();
    let text = |value: &str| Some(value.to_owned());
    assert_eq!(
        page.entries,
        [AuditEntry {
            id: 1,
            at: 7,
            actor: text("user:1/session"),
            action: "user.role_changed".to_owned(),
            kind: "user".to_owned(),
            key: "2".to_owned(),
            category: "security".to_owned(),
            before: text("user"),
            after: text("admin"),
        }]
    );
    assert_eq!(db.audit_log().unwrap(), page.entries);
}

/// A row that was written later has the higher id, also when the clock was set back in between.
#[test]
fn the_order_is_that_of_the_writes_not_of_the_clock() {
    let (_dir, db) = db();
    for at in [9000, 1000] {
        add(&db, (at, None, "updated", "settings", "signup", "resource"));
    }
    assert_eq!(ids(&db, ""), [2, 1]);
}

/// A filter that matches little does not read the whole table.
#[test]
fn a_filter_uses_an_index() {
    let (_dir, db) = sample();
    for (text, index) in [
        ("actor=user:1", "audit_log_by_actor"),
        ("actor=none", "audit_log_by_actor"),
        ("action=updated", "audit_log_by_action"),
        ("kind=settings&key=signup", "audit_log_by_object"),
    ] {
        let (sql, values) = statement(&query(text));
        let conn = db.lock().unwrap();
        let mut explain = conn.prepare(&format!("EXPLAIN QUERY PLAN {sql}")).unwrap();
        let plan: Vec<String> = explain
            .query_map(rusqlite::params_from_iter(values), |row| row.get(3))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        assert!(
            plan.iter().any(|step| step.contains(index)),
            "{text}: {plan:?}"
        );
        assert!(
            !plan.iter().any(|step| step.starts_with("SCAN")),
            "{text}: {plan:?}"
        );
    }
}

#[test]
fn the_purge_removes_what_is_older_and_keeps_the_newest_row() {
    let (_dir, db) = sample();
    assert_eq!(db.purge_audit_log(1000).unwrap(), 0, "not older");
    assert_eq!(db.purge_audit_log(1001).unwrap(), 1);
    assert_eq!(ids(&db, ""), [6, 5, 4, 3, 2]);
    assert_eq!(db.purge_audit_log(i64::MAX).unwrap(), 4);
    assert_eq!(ids(&db, ""), [6], "the newest stays, however old");
    assert_eq!(db.purge_audit_log(i64::MAX).unwrap(), 0);
    assert!(!db.awaits_bootstrap().unwrap(), "it is no new instance");
    add(&db, (1, None, "updated", "settings", "signup", "resource"));
    assert_eq!(ids(&db, ""), [7, 6], "no id is given out twice");
}

#[test]
fn the_purge_works_in_batches_oldest_first() {
    let (_dir, db) = db();
    let count = i64::try_from(AUDIT_PURGE_BATCH).unwrap() + 2;
    {
        let mut conn = db.lock().unwrap();
        let tx = conn.transaction().unwrap();
        for at in 0..count {
            let _rows = tx
                .execute(
                    "INSERT INTO audit_log (at, action, kind, key) VALUES (?1, 'x', 'y', 'z')",
                    [at],
                )
                .unwrap();
        }
        tx.commit().unwrap();
    }
    assert_eq!(db.purge_audit_log(count).unwrap(), AUDIT_PURGE_BATCH);
    assert_eq!(ids(&db, ""), [count, count - 1]);
    assert_eq!(db.purge_audit_log(count).unwrap(), 1);
    assert_eq!(ids(&db, ""), [count]);
}

#[derive(Debug, Clone)]
struct Made {
    at: i64,
    actor: Option<&'static str>,
    action: &'static str,
    key: &'static str,
    security: bool,
}

const ACTORS: [&str; 6] = [
    "user:1",
    "user:1/session",
    "user:1/token:2",
    "user:10",
    "user:10/session",
    "bootstrap",
];

fn made() -> impl Strategy<Value = Made> {
    (
        0..6_i64,
        proptest::option::of(proptest::sample::select(ACTORS.to_vec())),
        proptest::sample::select(vec!["updated", "user.enabled"]),
        proptest::sample::select(vec!["1", "2"]),
        any::<bool>(),
    )
        .prop_map(|(second, actor, action, key, security)| Made {
            at: second * 1000,
            actor,
            action,
            key,
            security,
        })
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    /// The pages of any filter are, put together, the rows that a plain reading of the rules chooses,
    /// whatever the size of a page.
    #[test]
    fn the_pages_are_the_rows_the_rules_choose(
        rows in proptest::collection::vec(made(), 0..25),
        actor in proptest::option::of(proptest::option::of(proptest::sample::select(ACTORS.to_vec()))),
        action in proptest::option::of(proptest::sample::select(vec!["updated", "user.enabled"])),
        key in proptest::option::of(proptest::sample::select(vec!["1", "2"])),
        category in proptest::option::of(proptest::sample::select(AuditCategory::ALL.to_vec())),
        from in proptest::option::of(0..6_i64),
        until in proptest::option::of(0..6_i64),
        limit in 1..8_u16,
    ) {
        let (_dir, db) = db();
        for row in &rows {
            let category = if row.security { "security" } else { "resource" };
            add(&db, (row.at, row.actor, row.action, "user", row.key, category));
        }
        let mut expected: Vec<i64> = (1..)
            .zip(&rows)
            .filter(|(_id, row)| match actor {
                None => true,
                Some(None) => row.actor.is_none(),
                Some(Some(name)) => row
                    .actor
                    .is_some_and(|who| who == name || who.starts_with(&format!("{name}/"))),
            })
            .filter(|(_id, row)| action.is_none_or(|action| row.action == action))
            .filter(|(_id, row)| key.is_none_or(|key| row.key == key))
            .filter(|(_id, row)| {
                category.is_none_or(|wanted| (wanted == AuditCategory::Security) == row.security)
            })
            .filter(|(_id, row)| from.is_none_or(|from| row.at >= from * 1000))
            .filter(|(_id, row)| until.is_none_or(|until| row.at < until * 1000))
            .map(|(id, _row)| id)
            .collect();
        expected.reverse();
        let mut query = AuditQuery {
            actor: actor.map(|name| match name {
                None => AuditActor::Nobody,
                Some(name) => AuditActor::Named(name.to_owned()),
            }),
            action: action.map(str::to_owned),
            kind: Some("user".to_owned()),
            key: key.map(str::to_owned),
            category,
            from: from.map(|second| second * 1000),
            until: until.map(|second| second * 1000),
            after: None,
            limit,
        };
        let mut found = Vec::new();
        loop {
            let page = db.audit_page(&query).unwrap();
            prop_assert!(page.entries.len() <= usize::from(limit));
            found.extend(page.entries.iter().map(|entry| entry.id));
            if page.next.is_none() {
                break;
            }
            query.after = page.next;
        }
        prop_assert_eq!(found, expected);
    }
}
