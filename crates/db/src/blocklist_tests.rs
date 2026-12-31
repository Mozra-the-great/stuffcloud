//! Tests of [`crate::blocklist`].

use stuffcloud_core::blocklist::BlocklistEntry;
use stuffcloud_core::blocklist_limits::BlocklistLimits;
use stuffcloud_core::hosting::Visibility;
use stuffcloud_core::moderation::{HandleReportRequest, SiteBlock};
use stuffcloud_core::session::{Role, UserKind};
use stuffcloud_core::site_report::{Reason, Report, ReportId};
use stuffcloud_core::subdomain::Subdomain;
use stuffcloud_core::zone::{Domain, Zone};

use super::*;
use crate::store::Change;
use crate::tests::publish;
use crate::{NewSite, SiteCreation, SiteHost, SiteName, Whose};

const NOW: i64 = 1_800_000_000_000;
const ONE: Digest = [1; 32];
const TWO: Digest = [2; 32];

struct Scene {
    _dir: tempfile::TempDir,
    db: Database,
    alice: i64,
}

fn ctx(dry_run: bool) -> WriteContext {
    WriteContext {
        now: NOW,
        actor: Some("user:9/session".to_owned()),
        dry_run,
    }
}

fn key(text: &str) -> EntryKey {
    EntryKey::parse(text).unwrap()
}

fn hash(digest: Digest) -> EntryKey {
    EntryKey::Sha256(digest)
}

fn by_hand(reason: &str) -> BlocklistEntry {
    BlocklistEntry {
        reason: reason.to_owned(),
        site: None,
    }
}

impl Scene {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let db = crate::tests::migrated(&dir.path().join("blocklist.sqlite3"));
        let alice = db
            .create_user("alice", UserKind::Person, Role::User, None, 1)
            .unwrap()
            .id;
        let zone = Domain::parse("example.org").unwrap();
        let none = Preconditions::default();
        let _zone = db
            .put_zone(&zone, &Zone::default(), None, &none, &ctx(false))
            .unwrap();
        Self {
            _dir: dir,
            db,
            alice,
        }
    }

    fn site(&self, name: &str) -> i64 {
        let zone = Domain::parse("example.org").unwrap();
        let label = Subdomain::parse(name).unwrap();
        let site = NewSite {
            zone: &zone,
            name: SiteName::Chosen(&label),
            visibility: Visibility::Internal,
            app_host: "app.example.net",
        };
        let host = SiteHost::Session {
            user_id: self.alice,
        };
        let SiteCreation::Created { site, .. } =
            self.db.create_site(&site, &host, &ctx(false)).unwrap()
        else {
            panic!("refused");
        };
        publish(&self.db, &zone, &label, 1);
        site.id
    }

    fn put(&self, key: &EntryKey, reason: &str) -> EntryWrite {
        self.db
            .put_blocklist_entry(
                key,
                &by_hand(reason),
                None,
                &Preconditions::default(),
                &ctx(false),
            )
            .unwrap()
    }

    fn block(&self, site: i64, block_content: bool) {
        let block = SiteBlock {
            note: "a bank".to_owned(),
            message: String::new(),
            appeal_note: String::new(),
            block_content,
        };
        let _written = self
            .db
            .put_site_block(site, &block, &Preconditions::default(), &ctx(false))
            .unwrap();
    }

    fn report(&self, host: &str) {
        self.report_again(7, host);
    }

    fn report_again(&self, number: u8, host: &str) {
        let report = Report {
            host: host.to_owned(),
            reason: Reason::Phishing,
            note: String::new(),
            at: NOW,
        };
        let id = ReportId::from_bytes([number; 16]);
        let _kept = self.db.take_report(id, &report, NOW).unwrap();
    }

    fn handle(&self, take_down: bool, block_content: bool) {
        self.handle_case(1, take_down, block_content);
    }

    fn handle_case(&self, case: i64, take_down: bool, block_content: bool) {
        let request = HandleReportRequest {
            take_down,
            note: "a bank".to_owned(),
            block_content,
            owner_message: String::new(),
            delete_site: false,
        };
        let _step = self
            .db
            .handle_case(case, &Preconditions::default(), &request, &ctx(false))
            .unwrap();
    }

    fn delete(&self, site: i64) {
        let _gone = self
            .db
            .delete_site(site, Whose::Everybody, &ctx(false))
            .unwrap();
    }

    fn note(&self, site: i64, digests: &[Digest]) -> Listed {
        self.db.note_digests(site, digests, &ctx(false)).unwrap()
    }

    fn keys(&self) -> Vec<EntryKey> {
        let (mut keys, unreadable) = self.db.blocklist().unwrap();
        assert_eq!(unreadable, 0);
        keys.sort_by_key(ToString::to_string);
        keys
    }

    /// The sites whose files have to be read.
    fn waiting(&self) -> Vec<i64> {
        let judged = self.db.judged_sites(0, 100).unwrap();
        judged.iter().map(|site| site.site_id).collect()
    }

    fn sql(&self, sql: &str) {
        self.db.lock().unwrap().execute_batch(sql).unwrap();
    }

    fn rows(&self, table: &str) -> i64 {
        let conn = self.db.lock().unwrap();
        conn.query_row(&format!("SELECT count(*) FROM {table}"), [], |row| {
            row.get(0)
        })
        .unwrap()
    }

    /// The actions of the audit log about the content of sites.
    fn log(&self) -> Vec<(String, String)> {
        let log = self.db.audit_log().unwrap().into_iter();
        log.filter(|row| row.action.starts_with("site.content"))
            .map(|row| (row.action, row.key))
            .collect()
    }
}

fn listed(added: u32) -> Listed {
    Listed { added, left_out: 0 }
}

fn stored(write: EntryWrite) -> PutOutcome {
    let EntryWrite::Stored(outcome) = write else {
        panic!("{write:?}");
    };
    *outcome
}

#[test]
fn an_entry_is_a_resource() {
    let scene = Scene::new();
    let path = key("path:*/wp-login.html");
    let PutOutcome::Written(written) = stored(scene.put(&path, "a kit")) else {
        panic!("not written");
    };
    assert_eq!(written.change, Change::Created);
    let PutOutcome::Written(written) = stored(scene.put(&path, "a kit")) else {
        panic!("not written");
    };
    assert_eq!(written.change, Change::Unchanged);
    let create_only = Preconditions {
        if_match: None,
        if_none_match: Some(stuffcloud_core::etag::Condition::parse("*").unwrap()),
    };
    let refused = scene
        .db
        .put_blocklist_entry(&path, &by_hand("b"), None, &create_only, &ctx(false))
        .unwrap();
    assert!(matches!(
        stored(refused),
        PutOutcome::PreconditionFailed { .. }
    ));
    let dry = scene
        .db
        .put_blocklist_entry(
            &hash(ONE),
            &by_hand("b"),
            None,
            &Preconditions::default(),
            &ctx(true),
        )
        .unwrap();
    assert!(matches!(stored(dry), PutOutcome::Written(_)));
    assert_eq!(scene.keys(), [path]);
}

#[test]
fn the_list_comes_in_pages_and_by_kind() {
    let scene = Scene::new();
    for text in ["text:evil.example", "path:*/a.html", "path:*/b.html"] {
        let _written = scene.put(&key(text), "a");
    }
    let page = |after, limit, kind| {
        let page = scene
            .db
            .blocklist_page(&BlocklistQuery { after, limit, kind })
            .unwrap();
        let keys: Vec<String> = page.entries.into_iter().map(|(key, _entry)| key).collect();
        (keys, page.next)
    };
    let (first, next) = page(0, 2, None);
    assert_eq!(first, ["text:evil.example", "path:*/a.html"]);
    assert_eq!(
        page(next.unwrap(), 2, None),
        (vec!["path:*/b.html".to_owned()], None)
    );
    assert_eq!(page(0, 3, None).1, None);
    assert_eq!(
        page(0, 9, Some(EntryKind::Path)).0,
        ["path:*/a.html", "path:*/b.html"]
    );
    assert_eq!(page(0, 9, Some(EntryKind::Sha256)).0, Vec::<String>::new());
    assert_eq!(
        scene.db.blocklist_counts().unwrap(),
        [
            (EntryKind::Sha256, 0, 10_000),
            (EntryKind::Path, 2, 100),
            (EntryKind::Text, 1, 50)
        ]
    );
}

#[test]
fn every_kind_has_its_own_end() {
    let scene = Scene::new();
    for number in 0..BlocklistLimits::default().texts {
        let written = scene.put(&key(&format!("text:number {number:03}")), "a");
        assert!(matches!(written, EntryWrite::Stored(_)), "{number}");
    }
    assert_eq!(scene.put(&key("text:one more"), "a"), EntryWrite::Full(50));
    // One that is there can be changed.
    assert!(matches!(
        stored(scene.put(&key("text:number 001"), "b")),
        PutOutcome::Written(_)
    ));
    assert!(matches!(
        scene.put(&key("path:*/a.html"), "a"),
        EntryWrite::Stored(_)
    ));
}

/// SF104: an admin sets the numbers, and a lower one takes nothing away.
#[test]
fn an_admin_sets_how_many_there_can_be() {
    let scene = Scene::new();
    let settings = |body: &str| {
        scene.sql(&format!(
            "INSERT INTO resources (kind, key, body, etag, created_at, updated_at) VALUES ('settings', 'blocklist', '{body}', '', 1, 1)
             ON CONFLICT (kind, key) DO UPDATE SET body = excluded.body"
        ));
    };
    settings(r#"{"hashes":1,"paths":1,"texts":2}"#);
    let garden = scene.site("garden");
    scene.block(garden, true);
    let only_one = Listed {
        added: 1,
        left_out: 1,
    };
    assert_eq!(scene.note(garden, &[ONE, TWO]), only_one);
    for text in ["text:number 1", "text:number 2"] {
        assert!(matches!(scene.put(&key(text), "a"), EntryWrite::Stored(_)));
    }
    assert_eq!(scene.put(&key("text:number 3"), "a"), EntryWrite::Full(2));
    settings(r#"{"hashes":1,"paths":1,"texts":1}"#);
    assert_eq!(scene.put(&key("text:number 3"), "a"), EntryWrite::Full(1));
    assert_eq!(
        scene.db.blocklist_counts().unwrap()[2],
        (EntryKind::Text, 2, 1)
    );
    // Settings that nobody can read are the defaults here, and a line in the log at the start.
    settings("{}");
    assert!(matches!(
        scene.put(&key("text:number 3"), "a"),
        EntryWrite::Stored(_)
    ));
    assert_eq!(
        scene.db.broken_site_settings().unwrap(),
        ["the settings group blocklist cannot be read"]
    );
}

#[test]
fn an_entry_that_cannot_be_read_blocks_nothing_and_is_counted() {
    let scene = Scene::new();
    let _written = scene.put(&hash(ONE), "a");
    scene.sql(
        "INSERT INTO resources (kind, key, body, etag, created_at, updated_at)
         VALUES ('blocklist-entry', 'regex:.*', 'x', 'x', 1, 1)",
    );
    assert_eq!(scene.db.blocklist().unwrap(), (vec![hash(ONE)], 1));
}

#[test]
fn the_content_of_a_blocked_site_goes_on_the_list_and_off_again() {
    let scene = Scene::new();
    let garden = scene.site("garden");
    scene.block(garden, false);
    assert_eq!(scene.waiting(), Vec::<i64>::new());
    scene.block(garden, true);
    assert_eq!(
        scene.db.judged_sites(0, 1).unwrap(),
        [JudgedSite {
            site_id: garden,
            site_base: "example.org".to_owned(),
            name: "garden".to_owned(),
            is_text: false,
        }]
    );
    assert_eq!(scene.db.judged_sites(garden, 1).unwrap(), []);
    let _own = scene.put(&hash(ONE), "by hand");
    assert_eq!(scene.note(garden, &[ONE, TWO]), listed(1));
    assert_eq!(scene.rows("judged_sites"), 0);
    assert_eq!(scene.keys(), [hash(ONE), hash(TWO)]);
    let stored = scene
        .db
        .get(BLOCKLIST_KIND, &hash(TWO).to_string())
        .unwrap()
        .unwrap();
    let expected = BlocklistEntry {
        reason: "garden.example.org: a bank".to_owned(),
        site: Some(garden),
    };
    assert_eq!(stored.body, canonical(&expected));
    assert_eq!(
        stored.etag,
        etag_for(BLOCKLIST_KIND, &hash(TWO).to_string(), &stored.body)
    );
    // Nobody asked for this one.
    assert_eq!(scene.note(garden, &[[3; 32]]), listed(0));
    scene.block(garden, false);
    assert_eq!(scene.keys(), [hash(ONE)]);
    let row = |action: &str| (action.to_owned(), garden.to_string());
    assert_eq!(
        scene.log(),
        [row("site.content_blocked"), row("site.content_allowed")]
    );
}

/// Another note about a block leaves its content on the list, and does not read the files again.
#[test]
fn a_changed_note_leaves_the_content_blocked() {
    let scene = Scene::new();
    let garden = scene.site("garden");
    scene.block(garden, true);
    assert_eq!(scene.note(garden, &[ONE]), listed(1));
    let block = SiteBlock {
        note: "another bank".to_owned(),
        message: String::new(),
        appeal_note: String::new(),
        block_content: true,
    };
    let written = scene
        .db
        .put_site_block(garden, &block, &Preconditions::default(), &ctx(false))
        .unwrap();
    assert!(
        matches!(
            written,
            crate::BlockWrite::Written {
                change: Change::Updated,
                ..
            }
        ),
        "{written:?}"
    );
    assert_eq!(scene.keys(), [hash(ONE)]);
    assert_eq!(scene.waiting(), Vec::<i64>::new());
}

#[test]
fn the_end_of_a_block_also_ends_what_waits() {
    let scene = Scene::new();
    let garden = scene.site("garden");
    scene.block(garden, true);
    let none = Preconditions::default();
    let _ended = scene
        .db
        .remove_site_block(garden, &none, &ctx(false))
        .unwrap();
    assert_eq!(scene.waiting(), Vec::<i64>::new());
    assert_eq!(scene.log(), []);
    // The second time with files that were read.
    scene.block(garden, true);
    let _listed = scene.note(garden, &[ONE]);
    let _ended = scene
        .db
        .remove_site_block(garden, &none, &ctx(false))
        .unwrap();
    assert_eq!(scene.keys(), []);
}

#[test]
fn a_refusal_is_in_the_audit_log() {
    let scene = Scene::new();
    let garden = scene.site("garden");
    scene.db.note_refused_content(garden, &ctx(true)).unwrap();
    assert_eq!(scene.log(), []);
    scene.db.note_refused_content(garden, &ctx(false)).unwrap();
    assert_eq!(
        scene.log(),
        [("site.content_refused".to_owned(), garden.to_string())]
    );
}

/// A second report about a blocked site puts its content on the list if that has not been done, and does not read it twice.
#[test]
fn a_second_decision_reads_the_content_once() {
    let scene = Scene::new();
    let garden = scene.site("garden");
    scene.block(garden, false);
    scene.report("garden.example.org");
    scene.handle(true, false);
    let listed_since = || {
        let (site, _owner) = scene.db.site_for_moderators(garden).unwrap().unwrap();
        site.blocked.unwrap().block.block_content
    };
    assert_eq!((scene.waiting(), listed_since()), (vec![], false));
    scene.report_again(8, "garden.example.org");
    scene.handle_case(2, true, true);
    assert_eq!((scene.waiting(), listed_since()), (vec![garden], true));
    assert_eq!(scene.note(garden, &[ONE]), listed(1));
    assert_eq!(scene.waiting(), Vec::<i64>::new());
    for (case, block_content) in [(3, true), (4, false)] {
        scene.report_again(u8::try_from(case).unwrap() + 6, "garden.example.org");
        scene.handle_case(case, true, block_content);
        assert_eq!((scene.waiting(), listed_since()), (vec![], true));
    }
}

#[test]
fn a_site_without_files_puts_nothing_on_the_list() {
    let scene = Scene::new();
    let garden = scene.site("garden");
    scene.block(garden, true);
    assert_eq!(scene.note(garden, &[]), listed(0));
    assert_eq!((scene.rows("judged_sites"), scene.log()), (0, vec![]));
}

#[test]
fn a_full_list_says_what_is_left_out() {
    let scene = Scene::new();
    let garden = scene.site("garden");
    scene.block(garden, true);
    scene.sql(&format!(
        "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < {})
         INSERT INTO resources (kind, key, body, etag, created_at, updated_at)
         SELECT 'blocklist-entry', 'sha256:' || i, '{{}}', '', 1, 1 FROM n",
        BlocklistLimits::default().hashes - 1
    ));
    assert_eq!(
        scene.note(garden, &[ONE, TWO]),
        Listed {
            added: 1,
            left_out: 1
        }
    );
}

/// The hashes of a site that is deleted while reports wait are kept until somebody has decided, whatever comes first.
#[test]
fn a_deleted_site_waits_for_the_moderator() {
    for read_first in [true, false] {
        for (take_down, block_content) in [(true, true), (true, false), (false, true)] {
            let scene = Scene::new();
            let garden = scene.site("garden");
            scene.report("garden.example.org");
            scene.delete(garden);
            assert_eq!(scene.waiting(), [garden]);
            if read_first {
                assert_eq!(scene.note(garden, &[ONE]), listed(0));
                assert_eq!((scene.keys(), scene.rows("judged_sites")), (vec![], 1));
                assert_eq!(scene.waiting(), Vec::<i64>::new());
            }
            scene.handle(take_down, block_content);
            if !read_first {
                let _listed = scene.note(garden, &[ONE]);
            }
            let blocks = take_down && block_content;
            let expected = if blocks { vec![hash(ONE)] } else { vec![] };
            let what = format!("{read_first} {take_down} {block_content}");
            assert_eq!(scene.keys(), expected, "{what}");
            assert_eq!(scene.rows("judged_sites"), 0, "{what}");
            if blocks {
                let entry = scene.db.get(BLOCKLIST_KIND, &hash(ONE).to_string());
                let body = entry.unwrap().unwrap().body;
                assert!(body.contains("garden.example.org: a bank"), "{body}");
                assert_eq!(scene.db.allow_site_content(garden, &ctx(true)).unwrap(), 1);
                assert_eq!(scene.keys().len(), 1);
                assert_eq!(scene.db.allow_site_content(garden, &ctx(false)).unwrap(), 1);
                assert_eq!(scene.keys(), []);
            }
        }
    }
}

/// A block is decided; that reports wait when its site is deleted changes nothing about it.
#[test]
fn a_decided_site_stays_decided() {
    let scene = Scene::new();
    let garden = scene.site("garden");
    scene.block(garden, true);
    scene.report("garden.example.org");
    scene.delete(garden);
    assert_eq!(scene.note(garden, &[ONE]), listed(1));
    scene.handle(false, false);
    assert_eq!(scene.keys(), [hash(ONE)]);
}

#[test]
fn nothing_is_kept_of_a_site_that_nobody_reported_or_that_has_no_files() {
    let scene = Scene::new();
    let garden = scene.site("garden");
    scene.delete(garden);
    let shed = scene.site("shed");
    scene.sql("UPDATE sites SET state = 'draft'");
    scene.report("shed.example.org");
    scene.delete(shed);
    assert_eq!(scene.rows("judged_sites"), 0);
}

#[test]
fn the_content_of_a_site_that_is_there_is_allowed_again() {
    let scene = Scene::new();
    let garden = scene.site("garden");
    scene.block(garden, true);
    let _listed = scene.note(garden, &[ONE, TWO]);
    assert_eq!(scene.db.allow_site_content(garden, &ctx(false)).unwrap(), 2);
    let (site, _owner) = scene.db.site_for_moderators(garden).unwrap().unwrap();
    assert!(!site.blocked.unwrap().block.block_content);
    assert_eq!(scene.db.allow_site_content(garden, &ctx(false)).unwrap(), 0);
}
