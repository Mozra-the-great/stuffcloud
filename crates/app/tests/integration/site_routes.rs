//! The route files that tell the web server which sites there are (H-03, ADR 0050), end to end: every request that
//! changes what is served has changed the files by the time it is answered.

use std::path::PathBuf;
use std::sync::Arc;

use axum::http::Method;
use serde_json::{Value, json};
use stuffcloud_app::server::router;
use stuffcloud_app::site_routes::SiteRoutes;
use stuffcloud_core::Subdomain;
use stuffcloud_core::hosting::Visibility;
use stuffcloud_core::session::Role;
use stuffcloud_core::zone::{Domain, Zone};
use stuffcloud_db::{NewSite, SiteCreation, SiteHost, SiteName, WriteContext};

use crate::common::{Browser, EPOCH, Policy, Reply, TestApp};

struct Scene {
    app: TestApp,
    admin: Browser,
    alice: i64,
    owner: Browser,
}

impl Scene {
    fn new() -> Self {
        let mut app = TestApp::frozen(Policy::Production).hosting_on();
        let directory = app.dir.path().join("routes");
        std::fs::create_dir(&directory).unwrap();
        let routes = SiteRoutes::new(Some(directory), app.dir.path().join("routes.lock"));
        app.state = app.state.clone().with_site_routes(Arc::new(routes));
        app.router = router(app.state.clone());
        let admin = app.login("root", Role::Admin);
        let owner = app.login("alice", Role::User);
        let alice = owner.session.user.id;
        Self {
            app,
            admin,
            alice,
            owner,
        }
    }

    fn root(&self) -> PathBuf {
        self.app.dir.path().join("routes")
    }

    /// `<base>/<file>` of every route.
    fn files(&self) -> Vec<String> {
        let mut files = Vec::new();
        for base in std::fs::read_dir(self.root()).unwrap() {
            let base = base.unwrap();
            for file in std::fs::read_dir(base.path()).unwrap() {
                let (base, file) = (base.file_name(), file.unwrap().file_name());
                files.push(format!("{}/{}", base.display(), file.display()));
            }
        }
        files.sort();
        files
    }

    async fn put(&self, target: &str, changes: &Value) -> Reply {
        let mut zone = serde_json::to_value(Zone::default()).unwrap();
        zone["public_sites"] = json!(true);
        for (field, value) in changes.as_object().unwrap() {
            zone[field] = value.clone();
        }
        let path = format!("/api/v1/zones/{target}");
        let headers = self.admin.write_headers();
        self.app
            .call(Method::PUT, &path, &headers, Some(&zone))
            .await
    }

    async fn put_ok(&self, target: &str, changes: &Value) {
        let reply = self.put(target, changes).await;
        assert!(reply.status.is_success(), "{}", reply.text());
    }

    /// Makes a published site as the routes of #49 will: through the state of the app, and nothing else.
    async fn site(&self, name: &'static str, visibility: Visibility) {
        let user_id = self.alice;
        let created = self
            .app
            .state
            .db(move |db| {
                let zone = Domain::parse("example.org").unwrap();
                let name = Subdomain::parse(name).unwrap();
                let created = db.create_site(
                    &NewSite {
                        zone: &zone,
                        name: SiteName::Chosen(&name),
                        visibility,
                        app_host: "app.example.com",
                    },
                    &SiteHost::Session { user_id },
                    &WriteContext {
                        now: EPOCH,
                        actor: None,
                        dry_run: false,
                    },
                )?;
                crate::common::publish(db, &zone, &name, EPOCH);
                Ok(created)
            })
            .await
            .unwrap();
        assert!(matches!(created, SiteCreation::Created { .. }));
    }

    async fn gauge(&self, name: &str) -> String {
        let text = self.app.get("/metrics").await.text();
        let start = format!("stuffcloud_site_routes_{name} ");
        let mut lines = text.lines().filter_map(|line| line.strip_prefix(&start));
        lines.next().unwrap().to_owned()
    }
}

#[tokio::test]
async fn the_routes_are_there_when_the_answer_is() {
    let scene = Scene::new();
    scene.put_ok("example.org", &json!({})).await;
    assert_eq!(scene.files(), Vec::<String>::new());
    scene.site("garden", Visibility::Public).await;
    scene.site("diary", Visibility::Internal).await;
    let sites = [
        "example.org/diary.internal-account",
        "example.org/garden.public-account",
    ];
    assert_eq!(scene.files(), sites);

    // The warning page of a zone (SPEC 5.2), off and on again.
    let off = json!({"interstitial": false});
    scene.put_ok("example.org?dry_run=true", &off).await;
    assert_eq!(scene.files(), sites);
    scene.put_ok("example.org", &off).await;
    assert_eq!(
        scene.files(),
        ["example.org/.no-interstitial", sites[0], sites[1]]
    );
    scene.put_ok("example.org", &json!({})).await;
    assert_eq!(scene.files(), sites);

    // A zone that is switched off, and on again.
    scene
        .put_ok("example.org", &json!({"enabled": false}))
        .await;
    assert_eq!(scene.files(), Vec::<String>::new());
    scene.put_ok("example.org", &json!({})).await;
    assert_eq!(scene.files(), sites);

    // The account goes, and its sites with it.
    let path = "/api/v1/admin/users/alice";
    let headers = scene.admin.write_headers();
    let gone = scene.app.call(Method::DELETE, path, &headers, None).await;
    assert_eq!(gone.status.as_u16(), 200, "{}", gone.text());
    assert_eq!(scene.files(), Vec::<String>::new());
}

/// The directory is gone, for example because a mount is missing: what Caddy serves is not known.
#[tokio::test]
async fn an_unreadable_directory_is_no_success() {
    let scene = Scene::new();
    scene.put_ok("example.org", &json!({})).await;
    assert_eq!(scene.app.get("/readyz").await.status.as_u16(), 200);
    assert_eq!(scene.gauge("unchecked").await, "0");
    std::fs::remove_dir(scene.root()).unwrap();

    let reply = scene.put("example.org", &json!({"enabled": false})).await;
    assert_eq!(reply.status.as_u16(), 503);
    let problem = reply.json();
    let slug = problem["type"].as_str().unwrap();
    assert!(slug.ends_with("#still-served"), "{slug}");
    let zone = scene
        .app
        .call(
            Method::GET,
            "/api/v1/zones/example.org",
            &scene.admin.read_headers(),
            None,
        )
        .await;
    assert_eq!(zone.json()["enabled"], false, "it is saved");
    let ready = scene.app.get("/readyz").await;
    assert_eq!(ready.status.as_u16(), 503);
    assert_eq!(
        ready.json()["detail"],
        "the web server may serve sites that the database does not want served"
    );
    assert_eq!(scene.gauge("unchecked").await, "1");

    // The same request again: nothing changes, and it is no success. Neither is the deletion of what is not there.
    let off = json!({"enabled": false});
    let again = scene.put("example.org", &off).await;
    assert_eq!(again.status.as_u16(), 503);
    let detail = again.json()["detail"].as_str().unwrap().to_owned();
    assert!(
        detail.starts_with("nothing had to be changed, but a site may still be served"),
        "{detail}"
    );
    let headers = scene.admin.write_headers();
    for path in ["/api/v1/zones/example.net", "/api/v1/admin/users/nobody"] {
        let gone = scene.app.call(Method::DELETE, path, &headers, None).await;
        assert_eq!(gone.status.as_u16(), 503, "{path}");
    }
    let planned = scene.put("example.org?dry_run=true", &off).await;
    assert_eq!(planned.status.as_u16(), 200, "a question promises nothing");

    std::fs::create_dir(scene.root()).unwrap();
    scene.put_ok("example.org", &off).await;
    scene.put_ok("example.org", &json!({})).await;
    assert_eq!(scene.app.get("/readyz").await.status.as_u16(), 200);
    assert_eq!(scene.gauge("unchecked").await, "0");
}

/// A site that cannot be put up is no danger: the instance stays ready, and the metrics say it.
#[tokio::test]
async fn a_site_that_is_not_served_is_in_the_metrics() {
    let scene = Scene::new();
    scene.put_ok("example.org", &json!({})).await;
    // A file where the directory of the zone has to be.
    std::fs::write(scene.root().join("example.org"), "").unwrap();
    scene.site("garden", Visibility::Public).await;
    assert_eq!(scene.gauge("missing").await, "1");
    assert_eq!(scene.gauge("left_open").await, "0");
    assert_eq!(scene.app.get("/readyz").await.status.as_u16(), 200);
}

/// SF54: disabling an account takes its sites offline, enabling it brings them back as they were.
#[tokio::test]
async fn the_sites_of_a_disabled_account_are_offline() {
    let scene = Scene::new();
    scene.put_ok("example.org", &json!({})).await;
    scene.site("garden", Visibility::Public).await;
    scene.site("diary", Visibility::Internal).await;
    let sites = [
        "example.org/diary.internal-account",
        "example.org/garden.public-account",
    ];
    assert_eq!(scene.files(), sites);
    let nobody = Vec::<String>::new();
    let set = async |state: &str, query: &str| {
        let body = json!({"role": "user", "state": state});
        let path = format!("/api/v1/admin/users/alice{query}");
        let headers = scene.admin.write_headers();
        scene
            .app
            .call(Method::PUT, &path, &headers, Some(&body))
            .await
    };

    let planned = set("disabled", "?dry_run=true").await.json();
    assert_eq!(planned["sites_offline"], 2);
    assert!(planned.get("sites_online").is_none(), "{planned}");
    assert_eq!(scene.files(), sites);

    // The files cannot be reached: it is saved, and no success, however often it is sent.
    let away = scene.app.dir.path().join("away");
    std::fs::rename(scene.root(), &away).unwrap();
    for detail in [
        "the change is saved, but a site may",
        "nothing had to be changed, but a site may",
    ] {
        let reply = set("disabled", "").await;
        assert_eq!(reply.status.as_u16(), 503, "{}", reply.text());
        let problem = reply.json();
        assert!(problem["type"].as_str().unwrap().ends_with("#still-served"));
        let said = problem["detail"].as_str().unwrap();
        assert!(said.starts_with(detail), "{said}");
    }
    std::fs::rename(&away, scene.root()).unwrap();
    assert_eq!(scene.files(), sites, "still there");
    let done = set("disabled", "").await;
    assert_eq!(done.status.as_u16(), 200, "{}", done.text());
    assert_eq!(done.json()["result"], "unchanged");
    assert_eq!(scene.files(), nobody);

    // The zone is off and on meanwhile: the account alone keeps them offline.
    scene
        .put_ok("example.org", &json!({"enabled": false}))
        .await;
    scene.put_ok("example.org", &json!({})).await;
    assert_eq!(scene.files(), nobody);

    let back = set("active", "").await;
    assert_eq!(back.status.as_u16(), 200, "{}", back.text());
    let back = back.json();
    assert_eq!(back["sites_online"], 2);
    assert!(back.get("sites_offline").is_none(), "{back}");
    assert_eq!(scene.files(), sites);
}

/// The owner deletes the account while a site cannot be taken down: only the deletion of the right account counts, and
/// it is done although it is no success.
#[tokio::test]
async fn an_owner_who_deletes_the_account_hears_that_a_site_may_be_up() {
    let scene = Scene::new();
    scene.put_ok("example.org", &json!({})).await;
    scene.site("garden", Visibility::Public).await;
    let sites = ["example.org/garden.public-account"];
    let delete = async |query: &str, tag: Option<&str>| {
        let mut headers = scene.owner.write_headers();
        headers.extend(tag.map(|tag| ("if-match".to_owned(), tag.to_owned())));
        let path = format!("/api/v1/account{query}");
        scene.app.call(Method::DELETE, &path, &headers, None).await
    };
    let away = scene.app.dir.path().join("away");
    std::fs::rename(scene.root(), &away).unwrap();

    let asked = delete("?dry_run=true", None).await;
    assert_eq!(asked.status.as_u16(), 200, "{}", asked.text());
    let tag = asked.header("etag").unwrap();
    // Refusals say nothing about the sites.
    assert_eq!(delete("", None).await.status.as_u16(), 428);
    let other = delete("", Some("\"another\"")).await;
    assert_eq!(other.status.as_u16(), 412, "{}", other.text());

    let reply = delete("", Some(tag)).await;
    assert_eq!(reply.status.as_u16(), 503, "{}", reply.text());
    let problem = reply.json();
    assert!(problem["type"].as_str().unwrap().ends_with("#still-served"));
    let said = problem["detail"].as_str().unwrap();
    assert!(
        said.starts_with("the change is saved, but a site may"),
        "{said}"
    );
    assert_eq!(delete("", Some(tag)).await.status.as_u16(), 401, "gone");

    std::fs::rename(&away, scene.root()).unwrap();
    assert_eq!(scene.files(), sites, "still there");
    scene.put_ok("example.org", &json!({})).await;
    assert_eq!(scene.files(), Vec::<String>::new());
}
