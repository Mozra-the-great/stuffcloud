//! What becomes of the files of the sites when an account is deleted (#49, ADR 0045, ADR 0058): they go, whatever happens in
//! between, nobody who takes a freed name sees them, and in the end nothing of them is in the database file either. While hosting
//! is switched off nobody would delete them, so an account that has any stays (#527).

use axum::body::Body;
use axum::http::Method;
use serde_json::json;
use stuffcloud_app::hosting::Hosting;
use stuffcloud_app::maintenance::clean_file;
use stuffcloud_app::site_work::{INTERVAL, keep_store, keep_time, open_store, spawn_store_keeper};
use stuffcloud_core::Subdomain;
use stuffcloud_core::hosting::Visibility;
use stuffcloud_core::session::HOUR_MS;
use stuffcloud_core::zone::Domain;
use stuffcloud_db::{NewSite, SiteCreation, SiteHost, SiteName, Traces, WriteContext};

use crate::common::{Browser, EPOCH, Reply, TestApp};
use crate::hosted::{
    DAY, Fault, GARDEN, Hosted, MEADOW, Piece, Script, When, eventually, killed, runtime, send,
};

const ACCOUNT: &str = "/api/v1/account";
const ALICE: &str = "/api/v1/admin/users/alice";

/// `who` deletes the own account, as the page does.
pub(crate) async fn delete_own(app: &TestApp, who: &Browser) {
    let mut headers = who.write_headers();
    let asked = format!("{ACCOUNT}?dry_run=true");
    let dry = app.call(Method::DELETE, &asked, &headers, None).await;
    let tag = dry.header("etag").unwrap().to_owned();
    headers.push(("if-match".to_owned(), tag));
    let gone = app.call(Method::DELETE, ACCOUNT, &headers, None).await;
    assert_eq!(gone.status, 200, "{}", gone.text());
}

/// `bob` tries to get the site at `path`.
async fn claim(hosted: &Hosted, path: &str) -> Reply {
    let body = json!({"visibility": "internal"});
    hosted.ask(&hosted.bob, Method::PUT, path, Some(body)).await
}

/// Two published sites, one of them with a new version.
async fn with_sites() -> Hosted {
    let hosted = Hosted::new().await;
    hosted.publish(GARDEN, b"one").await;
    let _version = hosted.version(GARDEN, b"two").await;
    hosted.publish(MEADOW, b"three").await;
    hosted
}

fn assert_no_files(hosted: &Hosted, step: &str) {
    assert_eq!(hosted.served(), Vec::<String>::new(), "{step}");
    assert_eq!(hosted.unserved(), Vec::<String>::new(), "{step}");
    let waiting = hosted.number("SELECT count(*) FROM site_removals");
    assert_eq!(waiting, 0, "{step}");
}

/// #503: what the server cannot read of a site must not keep its owner from leaving.
#[tokio::test]
async fn an_account_goes_with_a_site_that_cannot_be_read() {
    let hosted = with_sites().await;
    hosted.tamper("UPDATE sites SET state = 'later' WHERE id = 1");
    delete_own(&hosted.app, &hosted.alice).await;
    assert_eq!(hosted.number("SELECT count(*) FROM sites"), 0);
    hosted.keep_store().await;
    assert_no_files(&hosted, "a site that cannot be read");
}

/// The deletion wakes the store keeper, which else comes once a minute; the sites are offline before that.
#[tokio::test]
async fn the_files_go_right_after_the_account() {
    for by_admin in [false, true] {
        let hosted = with_sites().await;
        let an_hour = INTERVAL * 60;
        let keeper = spawn_store_keeper(hosted.app.state.clone(), an_hour).unwrap();
        eventually(|| hosted.store.calls().contains(&"sweep")).await;
        assert_eq!(hosted.routes().len(), 2);
        if by_admin {
            let gone = hosted.ask(&hosted.root, Method::DELETE, ALICE, None).await;
            assert_eq!(gone.status, 200, "{}", gone.text());
        } else {
            delete_own(&hosted.app, &hosted.alice).await;
        }
        assert_eq!(hosted.routes(), Vec::<String>::new());
        eventually(|| hosted.served().is_empty() && hosted.unserved().is_empty()).await;
        eventually(|| hosted.number("SELECT count(*) FROM site_removals") == 0).await;
        keeper.abort();
    }
}

/// The process dies between the deletion of the account and that of the files, or in the middle of it. The next start
/// deletes the rest, and nobody gets a name before.
#[test]
fn the_files_go_after_a_kill_at_every_step() {
    for (operation, when) in [
        // Before the store keeper did anything.
        ("", When::Before),
        ("discard", When::Before),
        ("discard", When::After),
        ("remove", When::Before),
        ("remove", When::After),
    ] {
        let step = format!("{operation} {when:?}");
        let hosted = killed(async {
            let hosted = with_sites().await;
            delete_own(&hosted.app, &hosted.alice).await;
            if !operation.is_empty() {
                let gate = hosted.store.hold(operation, when);
                let state = hosted.app.state.clone();
                let _running =
                    tokio::spawn(async move { keep_store(&state, false, &mut Vec::new()).await });
                gate.arrived().await;
            }
            hosted
        });
        runtime().block_on(async {
            let hosted = hosted.restarted().await;
            for site in [GARDEN, MEADOW] {
                let taken = claim(&hosted, site).await;
                taken.assert_problem(409, "name-taken");
            }
            hosted.keep_store().await;
            assert_no_files(&hosted, &step);
            for site in [GARDEN, MEADOW] {
                assert_eq!(claim(&hosted, site).await.status, 201, "{step}");
                let files = hosted
                    .ask(&hosted.bob, Method::GET, &format!("{site}/files"), None)
                    .await;
                assert_eq!(files.json(), json!({"files": []}), "{step}");
            }
        });
    }
}

/// While the store cannot be used the files stay, and so do the names; the operator sees that something waits. As soon as it
/// can be used again they go.
#[tokio::test]
async fn the_files_wait_for_a_store_that_cannot_be_used() {
    // The disk fails.
    let hosted = with_sites().await;
    delete_own(&hosted.app, &hosted.alice).await;
    hosted.store.fail("discard", Fault::Broken(When::Before));
    hosted.store.fail("remove", Fault::Broken(When::After));
    keep_store(&hosted.app.state, false, &mut Vec::new())
        .await
        .unwrap();
    assert_eq!(hosted.number("SELECT count(*) FROM site_removals"), 2);
    for site in [GARDEN, MEADOW] {
        claim(&hosted, site).await.assert_problem(409, "name-taken");
    }
    let metrics = hosted.app.get("/metrics").await.text();
    assert!(
        metrics.contains("\nstuffcloud_site_removals_waiting 2\n"),
        "{metrics}"
    );
    hosted.keep_store().await;
    assert_no_files(&hosted, "a failing disk");

    // The store is not open, and then hosting is switched off. An account that went before #527 left its files the same way.
    let hosted = with_sites().await;
    let Hosted {
        app,
        store,
        alice,
        bob,
        ..
    } = hosted;
    drop(store);
    let dir = app.sites_dir();
    let mut app = app.started_again().hosting(Hosting::new(Some(dir.clone())));
    delete_own(&app, &alice).await;
    let wanted = json!({"visibility": "internal"});
    for hosting in [Hosting::new(None), Hosting::new(Some(dir.clone()))] {
        app = app.started_again().hosting(hosting);
        let taken = app
            .call(Method::PUT, GARDEN, &bob.write_headers(), Some(&wanted))
            .await;
        assert!(taken.status.is_client_error() || taken.status.is_server_error());
        assert!(dir.join("example.org/garden/index.html").exists());
        assert_eq!(app.db.site_removals(0, 9).unwrap().len(), 2);
        let metrics = app.get("/metrics").await.text();
        assert!(
            metrics.contains("\nstuffcloud_site_removals_waiting 2\n"),
            "{metrics}"
        );
    }
    assert!(open_store(&app.state).await);
    keep_store(&app.state, true, &mut Vec::new()).await.unwrap();
    assert!(!dir.join("example.org/garden").exists());
    assert!(!dir.join("example.org/meadow").exists());
    assert_eq!(
        std::fs::read_dir(dir.join(".work/drafts")).unwrap().count(),
        0
    );
    assert_eq!(app.db.site_removals(0, 9).unwrap(), []);
}

/// The app of `hosted` after a restart, with its directory or with hosting switched off, and the three people.
struct Switched {
    app: TestApp,
    alice: Browser,
    bob: Browser,
    root: Browser,
}

impl Switched {
    fn off(hosted: Hosted) -> Self {
        let Hosted {
            app,
            store,
            alice,
            bob,
            root,
            ..
        } = hosted;
        drop(store);
        Self {
            app: app.started_again().hosting(Hosting::new(None)),
            alice,
            bob,
            root,
        }
    }

    /// Restarts the app.
    fn hosting(self, on: bool) -> Self {
        let dir = on.then(|| self.app.sites_dir());
        Self {
            app: self.app.started_again().hosting(Hosting::new(dir)),
            ..self
        }
    }

    async fn delete(&self, who: &Browser, path: &str, tag: Option<&str>) -> Reply {
        let mut headers = who.write_headers();
        headers.extend(tag.map(|tag| ("if-match".to_owned(), tag.to_owned())));
        self.app.call(Method::DELETE, path, &headers, None).await
    }

    /// The tag of the account of `who`, from the dry run of its deletion.
    async fn tag(&self, who: &Browser) -> String {
        let dry = self.delete(who, DRY, None).await;
        assert_eq!(dry.status, 200, "{}", dry.text());
        dry.header("etag").unwrap().to_owned()
    }

    fn waiting(&self) -> u64 {
        self.app.db.waiting_removals().unwrap().count
    }
}

const DRY: &str = "/api/v1/account?dry_run=true";

fn assert_files_remain(refused: &Reply) {
    let problem = refused.problem(409, "site-files-remain");
    let detail = problem["detail"].as_str().unwrap();
    assert!(
        detail.contains("hosting is switched off")
            && detail.contains("nothing was changed")
            && detail.contains("STUFFCLOUD_SITES_DIR"),
        "{detail}"
    );
}

/// #527: nobody would delete the files, so the account stays, whoever asks, and with everything it has. An account without
/// files goes as ever.
#[tokio::test]
async fn an_account_with_files_stays_while_hosting_is_off() {
    let hosted = with_sites().await;
    let routes = hosted.routes();
    let tag = {
        let dry = hosted.ask(&hosted.alice, Method::DELETE, DRY, None).await;
        dry.header("etag").unwrap().to_owned()
    };
    // Between the question and the answer hosting is switched off.
    let off = Switched::off(hosted);
    let rows = off.app.db.audit_log().unwrap().len();
    for (who, path, tag) in [
        (&off.alice, DRY, None),
        (&off.alice, ACCOUNT, Some(tag.as_str())),
        (&off.root, ALICE, None),
        (&off.root, "/api/v1/admin/users/alice?dry_run=true", None),
    ] {
        let refused = off.delete(who, path, tag).await;
        assert_files_remain(&refused);
        // The owner stays logged in.
        assert_eq!(refused.header("set-cookie"), None, "{path}");
    }
    // What the request itself lacks is said first.
    off.delete(&off.alice, ACCOUNT, None)
        .await
        .assert_problem(428, "precondition-required");
    off.delete(&off.alice, ACCOUNT, Some("\"other\""))
        .await
        .assert_problem(412, "precondition-failed");
    assert_eq!(off.app.db.audit_log().unwrap().len(), rows);
    assert_eq!(off.waiting(), 0);
    let headers = off.alice.read_headers();
    let garden = off.app.call(Method::GET, GARDEN, &headers, None).await;
    assert_eq!(garden.status, 200);
    assert_eq!(garden.json()["meta"]["state"], "published");
    assert!(
        routes
            .iter()
            .all(|route| off.app.routes_dir().join(route).exists())
    );
    // An account that has a name of a site, but never sent a file.
    let created = off
        .app
        .db
        .create_site(
            &NewSite {
                zone: &Domain::parse("example.org").unwrap(),
                name: SiteName::Chosen(&Subdomain::parse("shed").unwrap()),
                visibility: Visibility::Internal,
                app_host: "app.example.com",
            },
            &SiteHost::Session {
                user_id: off.bob.session.user.id,
            },
            &WriteContext {
                now: EPOCH,
                actor: None,
                dry_run: false,
            },
        )
        .unwrap();
    assert!(matches!(created, SiteCreation::Created { .. }));
    let bob = off.tag(&off.bob).await;
    let gone = off.delete(&off.bob, ACCOUNT, Some(&bob)).await;
    assert_eq!(gone.status, 200, "{}", gone.text());
    // Hosting is on again: the same question is still the right one.
    let on = off.hosting(true);
    let gone = on.delete(&on.alice, ACCOUNT, Some(&tag)).await;
    assert_eq!(gone.status, 200, "{}", gone.text());
    keep_store(&on.app.state, true, &mut Vec::new())
        .await
        .unwrap();
    assert_eq!(on.waiting(), 0);
    assert!(!on.app.sites_dir().join("example.org/garden").exists());
}

/// Whoever deletes the sites first gets no further: their files wait as well, also those of an account that an admin disabled.
/// They go when hosting is on once, and then the account does without it.
#[tokio::test]
async fn deleting_the_sites_first_is_no_way_around() {
    let mut off = Switched::off(with_sites().await);
    let version = off.app.db.sites_with_drafts(0, std::num::NonZeroU32::MIN);
    assert_eq!(version.unwrap().sites.len(), 1);
    for site in [GARDEN, MEADOW] {
        assert_eq!(off.delete(&off.alice, site, None).await.status, 200);
        assert_files_remain(&off.delete(&off.alice, DRY, None).await);
    }
    assert_eq!(off.waiting(), 2);
    off.app.disable("alice");
    assert_files_remain(&off.delete(&off.root, ALICE, None).await);
    let on = off.hosting(true);
    assert!(open_store(&on.app.state).await);
    keep_store(&on.app.state, true, &mut Vec::new())
        .await
        .unwrap();
    assert_eq!(on.waiting(), 0);
    off = on.hosting(false);
    let gone = off.delete(&off.root, ALICE, None).await;
    assert_eq!(gone.status, 200, "{}", gone.text());
}

/// The way of docs/ACCOUNT-DATA.md when the operator has deleted the directory: an empty one with the word of the operator, for as
/// long as it takes.
#[tokio::test]
async fn an_account_whose_files_are_lost_can_go() {
    let off = Switched::off(with_sites().await);
    let dir = off.app.sites_dir();
    std::fs::remove_dir_all(&dir).unwrap();
    assert_files_remain(&off.delete(&off.root, ALICE, None).await);
    std::fs::create_dir_all(dir.join(".work")).unwrap();
    std::fs::write(dir.join(".work/hand-over"), "").unwrap();
    let on = off.hosting(true);
    // The database still knows sites with files, so the directory is not used yet; the account can go all the same.
    assert!(!open_store(&on.app.state).await);
    let gone = on.delete(&on.root, ALICE, None).await;
    assert_eq!(gone.status, 200, "{}", gone.text());
    assert_eq!(on.waiting(), 2);
    keep_store(&on.app.state, true, &mut Vec::new())
        .await
        .unwrap();
    assert_eq!(on.waiting(), 0);
    let off = on.hosting(false);
    assert_eq!(off.waiting(), 0);
}

fn publish_request(hosted: &Hosted, version: &str) -> axum::http::Request<Body> {
    let mut request = axum::http::Request::post(format!("{version}/publish"));
    for (name, value) in hosted.alice.write_headers() {
        request = request.header(name, value);
    }
    request
        .header("content-type", "application/json")
        .body(Body::from("{}"))
        .unwrap()
}

/// The account goes while the store publishes a version of it. Neither the old nor the new version stays, whoever of the two
/// tasks is first, and the next owner of the name has nothing of it.
#[tokio::test]
async fn a_publish_that_is_running_brings_nothing_back() {
    for (operation, when) in [
        ("usage", When::Before),
        ("publish", When::Before),
        ("publish", When::After),
    ] {
        for keeper_first in [false, true] {
            let step = format!("{operation} {when:?}, keeper first: {keeper_first}");
            let hosted = Hosted::new().await;
            hosted.publish(GARDEN, b"one").await;
            let version = hosted.version(GARDEN, b"two").await;
            let gate = hosted.store.hold(operation, when);
            let running = send(&hosted, publish_request(&hosted, &version));
            gate.arrived().await;
            delete_own(&hosted.app, &hosted.alice).await;
            assert_eq!(hosted.routes(), Vec::<String>::new(), "{step}");
            if keeper_first {
                hosted.keep_store().await;
                assert_no_files(&hosted, &step);
                assert_eq!(claim(&hosted, GARDEN).await.status, 201, "{step}");
            }
            gate.open();
            let answer = running.await.unwrap();
            assert!(!answer.status().is_success(), "{step}");
            hosted.keep_store().await;
            assert_no_files(&hosted, &step);
            assert_eq!(hosted.routes(), Vec::<String>::new(), "{step}");
            if !keeper_first {
                assert_eq!(claim(&hosted, GARDEN).await.status, 201, "{step}");
            }
            let now = hosted
                .ask(&hosted.bob, Method::GET, GARDEN, None)
                .await
                .json();
            assert_eq!(now["meta"]["state"], "draft", "{step}");
            assert_eq!(now["meta"].get("version"), None, "{step}");
        }
    }
}

/// The account goes while a file of it arrives. Nothing of the file stays, whether the store keeper comes before its last
/// byte or after it.
#[tokio::test]
async fn an_upload_that_is_running_leaves_nothing() {
    for keeper_first in [false, true] {
        let hosted = Hosted::new().await;
        hosted.create(GARDEN).await;
        let version = hosted.version(GARDEN, b"one").await;
        let gate = hosted.store.hold("put", When::Before);
        let upload = Hosted::upload_request(
            &hosted.alice,
            &format!("{version}/files/late.txt"),
            Some("8"),
            Script::body([Piece::Data(b"half"), Piece::Data(b"half")]),
        );
        let running = send(&hosted, upload);
        gate.arrived().await;
        delete_own(&hosted.app, &hosted.alice).await;
        if keeper_first {
            hosted.keep_store().await;
            assert_no_files(&hosted, "before the last byte");
        }
        gate.open();
        let answer = running.await.unwrap();
        // Before the store keeper it is a file like any other that came right before the deletion.
        assert_eq!(answer.status().is_success(), !keeper_first);
        hosted.keep_store().await;
        assert_no_files(&hosted, "after it");
    }
}

/// A name that was in use for a day is held after the account too, for nobody. Whoever gets it in the end sees no file.
#[tokio::test]
async fn a_held_name_is_free_later_and_without_files() {
    let mut hosted = Hosted::new().await;
    hosted.publish(GARDEN, b"one").await;
    hosted.app.clock.advance(2 * DAY);
    hosted.logins_again();
    delete_own(&hosted.app, &hosted.alice).await;
    hosted.keep_store().await;
    assert_no_files(&hosted, "held");
    claim(&hosted, GARDEN)
        .await
        .assert_problem(409, "name-taken");
    hosted.app.clock.advance(90 * DAY);
    hosted.bob = hosted.app.session_for(hosted.bob.session.user.id);
    assert_eq!(claim(&hosted, GARDEN).await.status, 201);
    keep_time(&hosted.app.state).await.unwrap();
    assert_no_files(&hosted, "free");
}

/// Whether a file of the database, also its log, has `needle` in it.
fn database_has(app: &TestApp, needle: &str) -> bool {
    std::fs::read_dir(app.dir.path())
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.is_file())
        .any(|path| {
            let bytes = std::fs::read(path).unwrap();
            bytes
                .windows(needle.len())
                .any(|window| window == needle.as_bytes())
        })
}

/// The name of a site is needed until its files are gone, so the clean-up after the deletion comes too early for it. There is
/// another one after the files (#49).
#[tokio::test]
async fn the_names_of_the_sites_leave_the_database_file_after_the_files() {
    let mut hosted = Hosted::new().await;
    let sites =
        ["zebra-crossing", "zebra-finch"].map(|name| format!("/api/v1/sites/example.org/{name}"));
    let mut drafts = Vec::new();
    for site in &sites {
        hosted.publish(site, b"one").await;
        let version = hosted.version(site, b"two").await;
        drafts.push(version.rsplit('/').next().unwrap().to_owned());
    }
    let traces = |hosted: &Hosted| {
        let private = drafts.iter().map(String::as_str).chain(["zebra-"]);
        private
            .filter(|text| database_has(&hosted.app, text))
            .count()
    };
    delete_own(&hosted.app, &hosted.alice).await;
    assert_eq!(clean_file(&hosted.app.state).await, Some(Traces::Gone));
    assert_eq!(traces(&hosted), 3, "they are still needed");
    hosted.keep_store().await;
    assert_no_files(&hosted, "after the account");
    assert_eq!(clean_file(&hosted.app.state).await, Some(Traces::Waiting));
    hosted.app.clock.advance(HOUR_MS);
    assert_eq!(clean_file(&hosted.app.state).await, Some(Traces::Gone));
    assert_eq!(traces(&hosted), 0);
    // Whoever is still there keeps the own ones.
    hosted.bob = hosted.app.session_for(hosted.bob.session.user.id);
    assert_eq!(claim(&hosted, &sites[0]).await.status, 201);
    assert_eq!(traces(&hosted), 1);
}
