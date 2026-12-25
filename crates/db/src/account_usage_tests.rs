//! Tests of [`crate::account_usage`].

use stuffcloud_core::account_limits::AccountLimits;
use stuffcloud_core::session::{Role, UserKind};
use stuffcloud_core::zone::{Domain, Zone};

use super::*;
use crate::{Preconditions, WriteContext};

const NOW: i64 = 1_800_000_000_000;

const fn ctx() -> WriteContext {
    WriteContext {
        now: NOW,
        actor: None,
        dry_run: false,
    }
}

struct Scene {
    _dir: tempfile::TempDir,
    db: Database,
}

impl Scene {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let db = Database::open(&dir.path().join("usage.sqlite3")).unwrap();
        let _ = db.migrate().unwrap();
        let none = Preconditions::default();
        let org = Domain::parse("example.org").unwrap();
        let _ = db
            .put_zone(&org, &Zone::default(), None, &none, &ctx())
            .unwrap();
        Self { _dir: dir, db }
    }

    /// An account whose sites have so much: bytes, files and folders of each, and those of its new version.
    fn account(&self, login: &str, kind: UserKind, sites: &[([i64; 3], Option<[i64; 3]>)]) {
        let id = self
            .db
            .create_user(login, kind, Role::User, None, 1)
            .unwrap()
            .id;
        let conn = self.db.lock().unwrap();
        for (index, ([bytes, files, folders], version)) in sites.iter().enumerate() {
            let site: i64 = conn
                .query_row(
                    "INSERT INTO sites (zone_id, name, chosen, owner_id, visibility, created_at, updated_at, bytes, files, folders)
                     VALUES ((SELECT id FROM zones), ?1, 1, ?2, 'public', 1, 1, ?3, ?4, ?5) RETURNING id",
                    params![format!("{login}-{index}"), id, bytes, files, folders],
                    |row| row.get(0),
                )
                .unwrap();
            if let Some([bytes, files, folders]) = version {
                let _rows = conn
                    .execute(
                        "INSERT INTO site_drafts (site_id, draft, state, created_at, updated_at, bytes, files, folders)
                         VALUES (?1, ?2, 'draft', 1, 1, ?3, ?4, ?5)",
                        params![site, format!("{site:032x}"), bytes, files, folders],
                    )
                    .unwrap();
            }
        }
    }

    fn page(&self, after: Option<UsageCursor>, limit: u16) -> UsagePage {
        self.db
            .account_usage(&UsageQuery { after, limit }, NOW)
            .unwrap()
    }
}

fn names(page: &UsagePage) -> Vec<(&str, u64)> {
    page.accounts
        .iter()
        .map(|account| (account.login.as_str(), account.usage.storage()))
        .collect()
}

#[test]
fn the_accounts_are_sorted_by_what_their_sites_use() {
    let scene = Scene::new();
    assert_eq!(
        scene.page(None, 50),
        UsagePage {
            accounts: Vec::new(),
            next: None
        }
    );
    // Many empty files are more than one large one.
    scene.account("large", UserKind::Person, &[([9000, 1, 0], None)]);
    scene.account("many", UserKind::Person, &[([0, 3, 1], None)]);
    scene.account("empty", UserKind::Person, &[]);
    scene.account(
        "deploy",
        UserKind::Service,
        &[([10, 1, 0], Some([20, 1, 1])), ([30, 0, 0], None)],
    );
    let page = scene.page(None, 50);
    assert_eq!(
        names(&page),
        [
            ("many", 4 * 4096),
            ("large", 9000 + 4096),
            ("deploy", 60 + 3 * 4096),
            ("empty", 0)
        ]
    );
    assert_eq!(page.next, None);
}

#[test]
fn an_account_has_the_numbers_of_its_limits() {
    let scene = Scene::new();
    scene.account("alice", UserKind::Person, &[([5, 1, 0], None)]);
    let login = Login::parse("alice").unwrap();
    let own = AccountLimits {
        storage_megabytes: Some(7),
        ..AccountLimits::default()
    };
    let _ = scene
        .db
        .put_account_limits(&login, &own, &Preconditions::default(), &ctx())
        .unwrap();
    let expected = scene.db.account_limits(&login, NOW).unwrap().unwrap();
    assert_eq!(expected.in_effect.storage_megabytes, 7);
    assert_eq!(scene.page(None, 1).accounts, [expected]);
}

/// Page by page every account comes once, also where several use the same.
#[test]
fn the_pages_have_every_account_once() {
    let scene = Scene::new();
    for (login, bytes) in [("dora", 7), ("anna", 7), ("carl", 9), ("bert", 7)] {
        scene.account(login, UserKind::Person, &[([bytes, 0, 0], None)]);
    }
    scene.account("eva", UserKind::Person, &[]);
    scene.account("adam", UserKind::Person, &[]);
    let order = ["carl", "anna", "bert", "dora", "adam", "eva"];
    for limit in 1..=6_u16 {
        let mut found = Vec::new();
        let mut after = None;
        loop {
            let page = scene.page(after, limit);
            let last = page.next.is_none();
            assert!(last || page.accounts.len() == usize::from(limit), "{limit}");
            found.extend(page.accounts.into_iter().map(|account| account.login));
            after = page.next;
            if last {
                break;
            }
        }
        assert_eq!(found, order, "{limit}");
    }
    // A full page is not followed by an empty one.
    assert_eq!(scene.page(None, 6).next, None);
    let first = scene.page(None, 2);
    assert_eq!(first.next.unwrap().to_string(), "7-anna");
    // The account a page ended with can be gone.
    let gone = UsageCursor {
        storage: 7,
        login: Login::parse("anne").unwrap(),
    };
    assert_eq!(
        names(&scene.page(Some(gone), 2)),
        [("bert", 7), ("dora", 7)]
    );
}
