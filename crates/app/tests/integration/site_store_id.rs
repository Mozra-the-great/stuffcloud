//! Which directory belongs to which database (#503, ADR 0057, addendum): a disk that is not mounted, or that of another
//! instance, must cost neither versions nor deletions.

use std::path::{Path, PathBuf};
use std::time::Duration;

use axum::http::Method;
use serde_json::json;
use stuffcloud_app::hosting::Hosting;
use stuffcloud_app::site_work::{keep_store, open_store};
use stuffcloud_storage::FsStorage;
use tracing::subscriber::DefaultGuard;

use crate::common::{Browser, TestApp};
use crate::hosted::{GARDEN, Hosted, Log, MEADOW, tamper};

const REFUSED: &str = "is not the one of this database";

/// An app that has ended, with its database and its directory.
struct Ended {
    app: TestApp,
    alice: Browser,
    log: Log,
    _capture: DefaultGuard,
}

impl Ended {
    fn of(hosted: Hosted) -> Self {
        let Hosted {
            app,
            store,
            alice,
            log,
            capture,
            ..
        } = hosted;
        drop(store);
        Self {
            app: again(app),
            alice,
            log,
            _capture: capture,
        }
    }

    fn work(&self, file: &str) -> PathBuf {
        self.app.sites_dir().join(".work").join(file)
    }

    /// As after an update from a version that knew no ids.
    fn without_ids(&self) {
        std::fs::remove_file(self.work("store-id")).unwrap();
        self.forget_id();
    }

    fn forget_id(&self) {
        tamper(
            &self.app,
            "DELETE FROM instance_state WHERE name = 'site_store_id'",
        );
    }

    /// The disk is not mounted: the directory is there and empty. Returns where the files are.
    fn unmount(&self) -> PathBuf {
        let away = self.app.dir.path().join("away");
        std::fs::rename(self.app.sites_dir(), &away).unwrap();
        std::fs::create_dir(self.app.sites_dir()).unwrap();
        away
    }

    fn mount(&self, away: &Path) {
        std::fs::remove_dir_all(self.app.sites_dir()).unwrap();
        std::fs::rename(away, self.app.sites_dir()).unwrap();
    }

    fn ids(&self) -> (Option<String>, Option<String>) {
        (
            std::fs::read_to_string(self.work("store-id")).ok(),
            self.app.db.store_id().unwrap(),
        )
    }

    fn refusals(&self) -> usize {
        self.log.text().matches(REFUSED).count()
    }

    async fn has_version(&self, site: &str) -> bool {
        let headers = self.alice.read_headers();
        let reply = self.app.call(Method::GET, site, &headers, None).await;
        assert_eq!(reply.status, 200, "{}", reply.text());
        reply.json()["meta"].get("version").is_some()
    }

    fn removals(&self) -> u64 {
        self.app.db.waiting_removals().unwrap().count
    }
}

/// The app on the same database and directory, before it has opened the store.
fn again(app: TestApp) -> TestApp {
    let dir = app.sites_dir();
    app.started_again().hosting(Hosting::new(Some(dir)))
}

/// Point 10: the last site is deleted, and the disk is gone before its files are. They must not be forgotten.
#[tokio::test]
async fn deletions_wait_for_a_disk_that_is_not_mounted() {
    for with_ids in [true, false] {
        let hosted = Hosted::new().await;
        hosted.publish(GARDEN, b"one").await;
        let deleted = hosted
            .ask(&hosted.alice, Method::DELETE, GARDEN, None)
            .await;
        assert_eq!(deleted.status, 200);
        let ended = Ended::of(hosted);
        if !with_ids {
            ended.without_ids();
        }
        let away = ended.unmount();
        assert!(!open_store(&ended.app.state).await);
        assert_eq!((ended.refusals(), ended.removals()), (1, 1));
        let there = away.join("example.org/garden/index.html");
        assert!(there.exists());
        ended.mount(&away);
        keep_store(&ended.app.state, true, &mut Vec::new())
            .await
            .unwrap();
        assert_eq!(ended.removals(), 0);
        assert!(!ended.app.sites_dir().join("example.org/garden").exists());
        let (directory, database) = ended.ids();
        assert!(directory.is_some() && directory == database);
    }
}

/// Point 11: with nothing online but a new version, or one that is being published, both would be dropped.
#[tokio::test]
async fn versions_wait_for_a_disk_that_is_not_mounted() {
    for with_ids in [true, false] {
        let hosted = Hosted::new().await;
        for site in [GARDEN, MEADOW] {
            hosted.create(site).await;
            let _version = hosted.version(site, b"one").await;
        }
        hosted.tamper("UPDATE site_drafts SET state = 'publishing' WHERE site_id = 2");
        let ended = Ended::of(hosted);
        if !with_ids {
            ended.without_ids();
        }
        let away = ended.unmount();
        assert!(!open_store(&ended.app.state).await);
        assert_eq!(ended.refusals(), 1);
        ended.mount(&away);
        assert!(open_store(&ended.app.state).await);
        assert!(ended.has_version(GARDEN).await && ended.has_version(MEADOW).await);
    }
}

/// An update brings the ids, and nobody notices.
#[tokio::test]
async fn a_store_from_before_the_ids_goes_on() {
    let hosted = Hosted::new().await;
    hosted.publish(GARDEN, b"one").await;
    let _version = hosted.version(GARDEN, b"two").await;
    let ended = Ended::of(hosted);
    ended.without_ids();
    // Something that only the store has. Whoever has just met deletes nothing.
    let unknown = ended.work("drafts").join("0".repeat(32));
    std::fs::create_dir(&unknown).unwrap();
    assert!(open_store(&ended.app.state).await);
    let (directory, database) = ended.ids();
    assert!(directory.is_some() && directory == database);
    assert!(unknown.exists());
    assert!(ended.has_version(GARDEN).await);
    let app = again(ended.app);
    assert!(open_store(&app.state).await);
    assert!(
        !app.sites_dir()
            .join(".work/drafts")
            .join("0".repeat(32))
            .exists()
    );
}

/// A backup of the database from before the ids comes back together with its store, or alone. The files speak for it.
#[tokio::test]
async fn an_older_database_finds_its_store() {
    let hosted = Hosted::new().await;
    hosted.publish(GARDEN, b"one").await;
    let ended = Ended::of(hosted);
    let (before, _) = ended.ids();
    ended.forget_id();
    assert!(open_store(&ended.app.state).await);
    assert_eq!(ended.ids(), (before.clone(), before));
}

/// It ends between the two writes, also when nobody has sent a file yet.
#[tokio::test]
async fn ids_that_were_half_written_are_completed() {
    for with_site in [false, true] {
        let hosted = Hosted::new().await;
        if with_site {
            hosted.publish(GARDEN, b"one").await;
        }
        let ended = Ended::of(hosted);
        ended.without_ids();
        tamper(
            &ended.app,
            "CREATE TRIGGER broken BEFORE INSERT ON instance_state BEGIN SELECT RAISE(ABORT, 'broken'); END",
        );
        assert!(!open_store(&ended.app.state).await);
        let (written, database) = ended.ids();
        assert!(written.is_some() && database.is_none());
        tamper(&ended.app, "DROP TRIGGER broken");
        assert!(open_store(&ended.app.state).await);
        assert_eq!(ended.ids(), (written.clone(), written));
        assert_eq!(ended.refusals(), 0);
    }
}

/// The directory of another instance: refused, until the operator says on that disk that it is the right one.
#[tokio::test]
async fn the_operator_can_hand_a_directory_over() {
    let hosted = Hosted::new().await;
    hosted.publish(GARDEN, b"one").await;
    let _version = hosted.version(GARDEN, b"two").await;
    let ended = Ended::of(hosted);
    let foreign = "0123456789abcdef0123456789abcdef";
    std::fs::write(ended.work("store-id"), foreign).unwrap();
    for _ in 0..2 {
        assert!(!open_store(&ended.app.state).await);
    }
    assert_eq!(ended.refusals(), 2);
    assert!(ended.has_version(GARDEN).await);
    let (_, old) = ended.ids();

    std::fs::write(ended.work("hand-over"), "").unwrap();
    assert!(open_store(&ended.app.state).await);
    let (directory, database) = ended.ids();
    assert!(directory.is_some() && directory == database);
    // Neither the instance it came from nor the directory of before fits any more.
    assert!(directory.as_deref() != Some(foreign) && directory != old);
    assert!(!ended.work("hand-over").exists());
    assert!(ended.has_version(GARDEN).await);
    let app = again(ended.app);
    assert!(open_store(&app.state).await);
}

/// The files are lost, and an empty directory is all there is: the operator deletes the sites and hands it over.
#[tokio::test]
async fn an_empty_directory_is_used_when_the_operator_says_so() {
    let hosted = Hosted::new().await;
    hosted.publish(GARDEN, b"one").await;
    let ended = Ended::of(hosted);
    let _lost = ended.unmount();
    assert!(!open_store(&ended.app.state).await);
    std::fs::write(ended.work("hand-over"), "").unwrap();
    // The database still knows sites with files.
    assert!(!open_store(&ended.app.state).await);
    let headers = ended.alice.write_headers();
    let deleted = ended.app.call(Method::DELETE, GARDEN, &headers, None).await;
    assert_eq!(deleted.status, 200);
    keep_store(&ended.app.state, true, &mut Vec::new())
        .await
        .unwrap();
    assert_eq!((ended.removals(), ended.refusals()), (0, 0));
    let body = json!({"visibility": "internal"});
    let made = ended
        .app
        .call(Method::PUT, GARDEN, &headers, Some(&body))
        .await;
    assert_eq!(made.status, 201, "{}", made.text());
}

/// Point 14: without the swap of directories a publish has two steps. Something foreign in the place of the only site makes the
/// store look empty, and the reason has to be in the log.
#[tokio::test]
async fn a_blocked_publish_is_named_when_the_store_looks_empty() {
    let hosted = Hosted::new().await;
    hosted.publish(GARDEN, b"one").await;
    let version = hosted.version(GARDEN, b"two").await;
    let draft = version.rsplit('/').next().unwrap().to_owned();
    let ended = Ended::of(hosted);
    let dir = ended.app.sites_dir();
    let (site, moved) = (
        dir.join("example.org/garden"),
        ended.work("moved").join(&draft).join("example.org"),
    );
    std::fs::create_dir_all(&moved).unwrap();
    std::fs::rename(&site, moved.join("garden")).unwrap();
    std::fs::write(&site, "foreign").unwrap();
    let files = FsStorage::open(&dir, Duration::ZERO).await.unwrap();
    assert_eq!(files.unsettled().len(), 1);
    drop(files);
    assert!(!open_store(&ended.app.state).await);
    let log = ended.log.text();
    let reason = log.find("an interrupted publish needs the operator");
    assert!(reason.is_some() && log.contains(&draft), "{log}");
    std::fs::remove_file(&site).unwrap();
    assert!(open_store(&ended.app.state).await);
    assert!(site.join("index.html").exists());
}

/// It ends after the database has the new id and before the directory has it: the word of the operator still holds.
#[tokio::test]
async fn a_hand_over_that_was_cut_off_is_repeated() {
    let hosted = Hosted::new().await;
    hosted.publish(GARDEN, b"one").await;
    let ended = Ended::of(hosted);
    std::fs::write(ended.work("hand-over"), "").unwrap();
    // A directory in the place of the new id cannot be removed as a file.
    let blocked = ended.work("store-id.new");
    std::fs::create_dir(&blocked).unwrap();
    let (before, _) = ended.ids();
    assert!(!open_store(&ended.app.state).await);
    let (directory, database) = ended.ids();
    assert!(directory == before && database != before);
    std::fs::remove_dir(&blocked).unwrap();
    assert!(open_store(&ended.app.state).await);
    let (directory, database) = ended.ids();
    assert!(directory == database && directory != before);
}
