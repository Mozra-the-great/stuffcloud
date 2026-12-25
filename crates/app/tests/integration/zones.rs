//! Zones over the API (H-02, ADR 0047), end to end: the conventions of a resource, every write that would strand
//! sites, who may do what with which credential, and what `meta` says of the names that follow from the
//! configuration. The app of the tests is at `app.example.com`.

use axum::http::Method;
use serde_json::{Value, json};
use stuffcloud_core::Subdomain;
use stuffcloud_core::hosting::Visibility;
use stuffcloud_core::session::Role;
use stuffcloud_core::zone::{Domain, Zone};
use stuffcloud_db::{NewSite, SiteCreation, SiteHost, SiteName, WriteContext};

use crate::common::{Browser, EPOCH, Policy, Reply, TestApp, bearer};

const ZONES: &str = "/api/v1/zones";
const ORG: &str = "/api/v1/zones/example.org";
const COM: &str = "/api/v1/zones/example.com";

/// The default document with some fields changed.
fn zone(changes: &Value) -> Value {
    let mut document = serde_json::to_value(Zone::default()).unwrap();
    for (field, value) in changes.as_object().unwrap() {
        document[field] = value.clone();
    }
    document
}

/// An instance with an admin who is logged in, and the account `alice`.
struct Scene {
    app: TestApp,
    admin: Browser,
    alice: i64,
}

impl Scene {
    fn new() -> Self {
        let app = TestApp::frozen(Policy::Production);
        let admin = app.login("root", Role::Admin);
        let alice = app.login("alice", Role::User).session.user.id;
        Self { app, admin, alice }
    }

    async fn send(
        &self,
        method: Method,
        path: &str,
        extra: &[(&str, &str)],
        body: Option<&Value>,
    ) -> Reply {
        let mut headers = self.admin.write_headers();
        headers.extend(
            extra
                .iter()
                .map(|(name, value)| ((*name).to_owned(), (*value).to_owned())),
        );
        self.app.call(method, path, &headers, body).await
    }

    async fn put(&self, path: &str, changes: &Value) -> Reply {
        self.send(Method::PUT, path, &[], Some(&zone(changes)))
            .await
    }

    /// A `PUT` that has to go ahead.
    async fn put_ok(&self, path: &str, changes: &Value) -> Value {
        let reply = self.put(path, changes).await;
        assert!(
            matches!(reply.status.as_u16(), 200 | 201),
            "{}",
            reply.text()
        );
        reply.json()
    }

    async fn delete(&self, path: &str) -> Reply {
        self.send(Method::DELETE, path, &[], None).await
    }

    async fn get(&self, path: &str) -> Reply {
        self.app
            .call(Method::GET, path, &self.admin.read_headers(), None)
            .await
    }

    /// Makes the site `name` of `alice` in the zone `domain`.
    fn site(&self, domain: &str, name: &str, visibility: Visibility) {
        let created = self
            .app
            .db
            .create_site(
                &NewSite {
                    zone: &Domain::parse(domain).unwrap(),
                    name: SiteName::Chosen(&Subdomain::parse(name).unwrap()),
                    visibility,
                    app_host: "app.example.com",
                },
                &SiteHost::Session {
                    user_id: self.alice,
                },
                &WriteContext {
                    now: EPOCH,
                    actor: None,
                    dry_run: false,
                },
            )
            .unwrap();
        assert!(matches!(created, SiteCreation::Created { .. }));
    }

    /// The audit rows about zones: action and key.
    fn rows(&self) -> Vec<String> {
        let log = self.app.db.audit_log().unwrap().into_iter();
        log.filter(|row| row.kind == "zone")
            .map(|row| {
                let session = format!("user:{}/session", self.admin.session.user.id);
                assert_eq!(row.actor, Some(session));
                format!("{} {}", row.action, row.key)
            })
            .collect()
    }
}

#[tokio::test]
async fn a_zone_follows_the_conventions_of_a_resource() {
    let scene = Scene::new();
    assert_eq!(scene.get(ZONES).await.json(), json!({"zones": []}));
    scene.get(ORG).await.assert_problem(404, "not-found");
    scene.delete(ORG).await.assert_problem(404, "not-found");

    let settings = json!({
        "sub_level": "web",
        "hosting_accounts": ["root", "alice"],
        "reserved_names": ["vault", "auth"],
        "dns_provider": "example-dns",
    });
    let dry = scene.put(&format!("{ORG}?dry_run=true"), &settings).await;
    assert_eq!(dry.status, 200, "{}", dry.text());
    assert_eq!(dry.json()["result"], "created");
    assert_eq!(dry.json()["dry_run"], true);
    scene.get(ORG).await.assert_problem(404, "not-found");
    assert_eq!(scene.rows(), [""; 0]);

    let created = scene.put(ORG, &settings).await;
    assert_eq!(created.status, 201, "{}", created.text());
    let etag = created.header("etag").unwrap().to_owned();
    assert_eq!(dry.header("etag"), Some(etag.as_str()));
    let written = created.json();
    assert_eq!(written["result"], "created");
    assert_eq!(written["dry_run"], false);
    let resource = &written["resource"];
    assert_eq!(resource["hosting_accounts"], json!(["alice", "root"]));
    assert_eq!(resource["reserved_names"], json!(["auth", "vault"]));
    let meta = &resource["meta"];
    assert_eq!(meta.pointer("/domain"), Some(&json!("example.org")));
    assert_eq!(meta["site_base"], "web.example.org");
    assert_eq!(meta["derived_names"], json!([]));
    assert_eq!(meta["etag"], etag.as_str());
    assert_eq!(meta["created_at"], meta["updated_at"]);
    assert!(meta.get("managed").is_none());

    let read = scene.get(ORG).await;
    assert_eq!(read.status, 200);
    assert_eq!(read.header("etag"), Some(etag.as_str()));
    assert_eq!(&read.json(), resource);
    // What was read, sent back, changes nothing; so does another order.
    let same = scene
        .send(Method::PUT, ORG, &[("if-match", &etag)], Some(&read.json()))
        .await;
    assert_eq!(same.status, 200, "{}", same.text());
    assert_eq!(same.json()["result"], "unchanged");
    assert_eq!(same.json()["diff"], json!([]));
    assert_eq!(
        scene.put(ORG, &settings).await.json()["result"],
        "unchanged"
    );
    assert_eq!(scene.rows(), ["created example.org"]);

    let mut off = settings.clone();
    off["enabled"] = json!(false);
    let stale = [("if-match", "\"stale\"")];
    let refused = scene
        .send(Method::PUT, ORG, &stale, Some(&zone(&off)))
        .await;
    refused.assert_problem(412, "precondition-failed");
    let only_new = [("if-none-match", "*")];
    let refused = scene
        .send(Method::PUT, ORG, &only_new, Some(&zone(&off)))
        .await;
    refused.assert_problem(412, "precondition-failed");
    let updated = scene
        .send(
            Method::PUT,
            &format!("{ORG}?managed=true"),
            &[("if-match", &etag)],
            Some(&zone(&off)),
        )
        .await;
    assert_eq!(updated.status, 200, "{}", updated.text());
    assert_eq!(
        updated.json()["diff"],
        json!([
            {"pointer": "/enabled", "before": true, "after": false},
            {"pointer": "/meta/managed", "before": false, "after": true},
        ])
    );
    assert_eq!(updated.json()["resource"]["meta"]["managed"], true);

    let list = scene.get(ZONES).await.json();
    assert_eq!(list["zones"], json!([updated.json()["resource"]]));

    let refused = scene.send(Method::DELETE, ORG, &stale, None).await;
    refused.assert_problem(412, "precondition-failed");
    let dry = scene.delete(&format!("{ORG}?dry_run=true")).await;
    assert_eq!(dry.json()["dry_run"], true);
    let deleted = scene.delete(ORG).await;
    assert_eq!(deleted.status, 200);
    assert_eq!(deleted.json()["result"], "deleted");
    assert_eq!(deleted.json()["dry_run"], false);
    assert_eq!(deleted.json()["diff"], dry.json()["diff"]);
    assert!(deleted.json().get("resource").is_none());
    scene.get(ORG).await.assert_problem(404, "not-found");
    assert_eq!(
        scene.rows(),
        [
            "created example.org",
            "updated example.org",
            "managed.set example.org",
            "deleted example.org",
            "managed.cleared example.org",
        ]
    );
}

#[tokio::test]
async fn a_wrong_request_is_refused_with_its_reason() {
    let scene = Scene::new();
    for key in [
        "example",
        "Example.org",
        "192.0.2.1",
        "example.org.",
        "*.example.org",
    ] {
        let path = format!("{ZONES}/{key}");
        let refused = scene.put(&path, &json!({})).await;
        let problem = refused.problem(400, "bad-request");
        let detail = problem["detail"].as_str().unwrap();
        assert!(
            detail.starts_with(&format!("{key:?} is not the domain of a zone: ")),
            "{detail}"
        );
        scene.get(&path).await.assert_problem(404, "not-found");
        scene.delete(&path).await.assert_problem(404, "not-found");
    }
    for query in ["dry_run=yes", "managed=1", "force=true"] {
        let refused = scene.put(&format!("{ORG}?{query}"), &json!({})).await;
        refused.assert_problem(400, "bad-request");
    }
    let refused = scene.delete(&format!("{ORG}?managed=true")).await;
    refused.assert_problem(400, "bad-request");

    // Several fields at once, and each unknown account at its place in the document that was sent.
    let refused = scene
        .put(
            ORG,
            &json!({"sub_level": "a.b", "reserved_names": ["ok-name", "x"]}),
        )
        .await;
    let pointers: Vec<Value> = refused.problem(422, "validation-failed")["errors"]
        .as_array()
        .unwrap()
        .iter()
        .map(|error| error["pointer"].clone())
        .collect();
    assert_eq!(pointers, ["/sub_level", "/reserved_names/1"]);
    let refused = scene
        .put(ORG, &json!({"hosting_accounts": ["zoe", "alice", "bert"]}))
        .await;
    assert_eq!(
        refused.problem(422, "validation-failed")["errors"],
        json!([
            {
                "pointer": "/hosting_accounts/0",
                "code": "invalid_value",
                "detail": "no account has the login name \"zoe\"",
            },
            {
                "pointer": "/hosting_accounts/2",
                "code": "invalid_value",
                "detail": "no account has the login name \"bert\"",
            },
        ])
    );
    // With the domain it would be too long for the names of sites.
    let long = format!("{}.{}.{}", "a".repeat(63), "b".repeat(63), "c".repeat(60));
    let refused = scene
        .put(&format!("{ZONES}/{long}"), &json!({"sub_level": "web"}))
        .await;
    assert_eq!(
        refused.problem(422, "validation-failed")["errors"][0]["pointer"],
        "/sub_level"
    );
    let text = [("content-type", "text/plain")];
    let mut headers = scene.admin.write_headers();
    headers.extend(text.map(|(name, value)| (name.to_owned(), value.to_owned())));
    let refused = scene.app.call(Method::PUT, ORG, &headers, None).await;
    refused.assert_problem(415, "unsupported-media-type");
    assert_eq!(scene.rows(), [""; 0]);
}

/// What the app address and nested zones reserve is in `meta`, in both zones, and follows each change.
#[tokio::test]
async fn meta_names_what_follows_from_the_configuration() {
    let scene = Scene::new();
    let of_app = json!({"name": "app", "from": "app", "address": "app.example.com"});
    let created = scene.put_ok(COM, &json!({})).await;
    assert_eq!(
        created["resource"]["meta"]["derived_names"],
        json!([of_app])
    );
    let _nested = scene
        .put_ok(
            &format!("{ZONES}/web.example.com"),
            &json!({"enabled": false}),
        )
        .await;
    let of_zone = json!({"name": "web", "from": "zone", "address": "web.example.com"});
    let list = scene.get(ZONES).await.json();
    assert_eq!(
        list["zones"][0]["meta"]["derived_names"],
        json!([of_app, of_zone])
    );
    assert_eq!(list["zones"][1]["meta"]["derived_names"], json!([]));

    // Two zones with one site base: refused, whichever comes second.
    let refused = scene.put(COM, &json!({"sub_level": "web"})).await;
    assert_eq!(
        refused.problem(409, "conflict")["detail"],
        "the zone \"web.example.com\" already has the same site base"
    );
    // The own old site base reserves nothing in the plan of the new one.
    let _moved = scene.put_ok(ORG, &json!({"sub_level": "web"})).await;
    let plan = scene
        .put_ok(&format!("{ORG}?dry_run=true"), &json!({}))
        .await;
    assert_eq!(plan["resource"]["meta"]["site_base"], "example.org");
    assert_eq!(plan["resource"]["meta"]["derived_names"], json!([]));
}

/// SPEC 10.3: each write that would strand a site is refused with the site, in a dry run too, and nothing
/// is written.
#[tokio::test]
async fn a_write_that_would_strand_sites_lists_them() {
    let scene = Scene::new();
    let open = json!({"public_sites": true});
    let _zone = scene.put_ok(ORG, &open).await;
    scene.site("example.org", "garden", Visibility::Public);
    let before = scene.get(ORG).await.json();
    let nested = format!("{ZONES}/garden.example.org");
    let below = format!("{ZONES}/a.garden.example.org");
    let cases = [
        (
            ORG,
            json!({"public_sites": true, "sub_level": "web"}),
            "sub_level",
        ),
        (ORG, json!({}), "public_sites"),
        (
            ORG,
            json!({"public_sites": true, "reserved_names": ["garden"]}),
            "reserved_name",
        ),
        (nested.as_str(), json!({}), "nested_zone"),
        (below.as_str(), json!({}), "nested_zone"),
    ];
    let expected = |reason: &str| {
        json!({
            "total": 1,
            "sites": [{
                "address": "garden.example.org",
                "zone": "example.org",
                "name": "garden",
                "visibility": "public",
                "reason": reason,
            }],
        })
    };
    for (path, changes, reason) in cases {
        for query in ["", "?dry_run=true"] {
            let refused = scene.put(&format!("{path}{query}"), &changes).await;
            let problem = refused.problem(409, "stranded-sites");
            assert_eq!(problem["affected_sites"], expected(reason), "{path}");
        }
    }
    for query in ["", "?dry_run=true"] {
        let refused = scene.delete(&format!("{ORG}{query}")).await;
        let problem = refused.problem(409, "stranded-sites");
        assert_eq!(problem["affected_sites"], expected("zone_deleted"));
    }
    // The list of the whole instance is a settings group.
    let refused = scene
        .send(
            Method::PUT,
            "/api/v1/settings/reserved-names",
            &[],
            Some(&json!({"names": ["garden"]})),
        )
        .await;
    let problem = refused.problem(409, "stranded-sites");
    assert_eq!(problem["affected_sites"], expected("reserved_name"));
    assert_eq!(scene.get(ORG).await.json(), before);
    assert_eq!(scene.rows(), ["created example.org"]);

    // Switching off and letting nobody host strand nothing.
    let off = json!({"public_sites": true, "enabled": false, "hosting_roles": []});
    assert_eq!(scene.put_ok(ORG, &off).await["result"], "updated");
}

/// Zones are for admins and for tokens with the scope; a token writes without a step-up, so that automation can.
#[tokio::test]
async fn only_admins_and_their_tokens_get_to_zones() {
    let scene = Scene::new();
    let _zone = scene.put_ok(ORG, &json!({})).await;
    let app = &scene.app;
    let body = zone(&json!({"enabled": false}));
    let reader = app.service_token("reader", Role::Admin, &["admin:zones:read"]);
    let writer = app.service_token("writer", Role::Admin, &["admin:zones:write"]);
    let other = app.service_token("other", Role::Admin, &["admin:settings:write"]);
    // The scope does not help without the role.
    let weak = app.service_token("weak", Role::Moderator, &["admin:zones:write"]);
    let user = app.login("bob", Role::User);
    let moderator = app.login("mod", Role::Moderator);
    let callers = [
        (user.write_headers(), 403, 403),
        (moderator.write_headers(), 403, 403),
        (vec![bearer(&weak)], 403, 403),
        (vec![bearer(&other)], 403, 403),
        (vec![bearer(&reader)], 200, 403),
        (vec![bearer(&writer)], 200, 200),
        (scene.admin.write_headers(), 200, 200),
    ];
    for (index, (headers, read, write)) in callers.iter().enumerate() {
        for path in [ZONES, ORG] {
            let reply = app.call(Method::GET, path, headers, None).await;
            assert_eq!(reply.status, *read, "{index} {path}");
        }
        let path = format!("{ORG}?dry_run=true");
        let reply = app.call(Method::PUT, &path, headers, Some(&body)).await;
        assert_eq!(reply.status, *write, "{index}: {}", reply.text());
        let reply = app.call(Method::DELETE, &path, headers, None).await;
        assert_eq!(reply.status, *write, "{index}: {}", reply.text());
    }
    app.get(ZONES).await.assert_problem(401, "unauthenticated");
    app.put_json(ORG, &body, &[])
        .await
        .assert_problem(401, "unauthenticated");
}

impl Scene {
    /// What was released, from the audit log: kind and key.
    fn releases(&self) -> Vec<String> {
        let actor = format!("user:{}/session", self.admin.session.user.id);
        let log = self.app.db.audit_log().unwrap().into_iter();
        log.filter(|row| row.action == "released")
            .map(|row| {
                assert_eq!(row.actor.as_ref(), Some(&actor));
                format!("{} {}", row.kind, row.key)
            })
            .collect()
    }

    /// Notes that the site was published a day ago, so its name is held when it is deleted.
    fn publish(&self, domain: &str, name: &str) {
        let (domain, name) = (
            Domain::parse(domain).unwrap(),
            Subdomain::parse(name).unwrap(),
        );
        let day_before = EPOCH - 86_400_000;
        crate::common::publish(&self.app.db, &domain, &name, day_before);
    }

    /// Makes the site `name` of `alice` in the zone `domain`, in use for a day, and deletes it.
    fn held(&self, domain: &str, name: &str) {
        self.site(domain, name, Visibility::Internal);
        self.publish(domain, name);
        crate::common::delete_site(
            &self.app.db,
            &Domain::parse(domain).unwrap(),
            &Subdomain::parse(name).unwrap(),
            &WriteContext {
                now: EPOCH,
                actor: None,
                dry_run: false,
            },
        );
    }
}

/// #457: an admin sees the names that are held in a zone, and ends a hold before its time.
#[tokio::test]
async fn an_admin_releases_a_held_name() {
    let scene = Scene::new();
    let held = format!("{ORG}/held-names");
    let garden = format!("{held}/garden");
    scene.get(&held).await.assert_problem(404, "not-found");
    scene.delete(&garden).await.assert_problem(404, "not-found");
    let _zone = scene.put_ok(ORG, &json!({})).await;
    assert_eq!(scene.get(&held).await.json(), json!({"held_names": []}));
    for name in ["garden", "shed", "notes"] {
        scene.held("example.org", name);
    }
    let entry = |name: &str| {
        json!({
            "name": name,
            "address": format!("{name}.example.org"),
            "owner": "alice",
            "held_until": stuffcloud_app::resource::rfc3339(EPOCH + 90 * 86_400_000).unwrap(),
        })
    };
    assert_eq!(
        scene.get(&format!("{held}?limit=2")).await.json(),
        json!({"held_names": [entry("garden"), entry("notes")], "next": "notes"})
    );
    assert_eq!(
        scene
            .get(&format!("{held}?limit=2&after=notes"))
            .await
            .json(),
        json!({"held_names": [entry("shed")]})
    );
    let problem = scene.get(&format!("{held}?limit=0")).await;
    assert_eq!(
        problem.problem(400, "bad-request")["detail"],
        "parameter \"limit\" must be a number from 1 to 200"
    );

    let dry = scene.delete(&format!("{garden}?dry_run=true")).await;
    assert_eq!(dry.status, 200, "{}", dry.text());
    assert_eq!(
        dry.json(),
        json!({"dry_run": true, "released": entry("garden")})
    );
    assert_eq!(
        scene.get(&held).await.json()["held_names"][0]["name"],
        "garden"
    );
    let done = scene.delete(&garden).await;
    assert_eq!(done.status, 200, "{}", done.text());
    assert_eq!(
        done.json(),
        json!({"dry_run": false, "released": entry("garden")})
    );
    assert_eq!(
        scene.get(&held).await.json()["held_names"][0]["name"],
        "notes"
    );
    let again = scene.delete(&garden).await;
    assert_eq!(
        again.problem(404, "not-found")["detail"],
        "the name \"garden\" is not held in a zone \"example.org\""
    );
    let log = scene.app.db.audit_log().unwrap().into_iter();
    let rows: Vec<(String, String, Option<String>)> = log
        .filter(|row| row.kind == "site-name")
        .map(|row| (row.action, row.key, row.actor))
        .collect();
    let actor = format!("user:{}/session", scene.admin.session.user.id);
    assert_eq!(
        rows,
        [(
            "released".to_owned(),
            "garden.example.org".to_owned(),
            Some(actor)
        )]
    );
}

/// #457: a zone may take a held name as its site base, but the answer says so, before and after the write.
#[tokio::test]
async fn a_zone_on_a_held_name_is_told() {
    let scene = Scene::new();
    let _zone = scene.put_ok(ORG, &json!({})).await;
    scene.held("example.org", "garden");
    let garden = "/api/v1/zones/garden.example.org";
    let dry = format!("{garden}?dry_run=true");
    for path in [dry.as_str(), garden] {
        let written = scene.put_ok(path, &json!({})).await;
        assert_eq!(written["result"], "created");
        assert_eq!(written["held_name"]["address"], "garden.example.org");
        assert_eq!(written["held_name"]["owner"], "alice");
    }
    // Not again for a change that has nothing to do with it, but for a new base.
    let off = scene.put_ok(garden, &json!({"enabled": false})).await;
    assert_eq!(off["result"], "updated");
    assert_eq!(off.get("held_name"), None);
    let moved = scene.put_ok(&dry, &json!({"sub_level": "web"})).await;
    assert_eq!(moved["held_name"]["name"], "garden");
    let other = scene.put_ok(COM, &json!({})).await;
    assert_eq!(other.get("held_name"), None);
}

/// #457: the former address of the app is reserved in every zone around it, and `meta` says why.
#[tokio::test]
async fn a_former_address_of_the_app_is_a_derived_name() {
    let scene = Scene::new();
    let db = &scene.app.db;
    db.hold_app_address("stuff.example.org", EPOCH).unwrap();
    db.hold_app_address("app.example.com", EPOCH).unwrap();
    let expected = json!([{"name": "stuff", "from": "former_app", "address": "stuff.example.org"}]);
    let written = scene.put_ok(ORG, &json!({})).await;
    assert_eq!(written["resource"]["meta"]["derived_names"], expected);
    assert_eq!(
        scene.get(ORG).await.json()["meta"]["derived_names"],
        expected
    );
    assert_eq!(
        scene.get(ZONES).await.json()["zones"][0]["meta"]["derived_names"],
        expected
    );
}

/// #457: a stored list that lost its shape is an error that says what to do, and an admin gets out of it alone.
#[tokio::test]
async fn an_unreadable_list_of_names_can_be_replaced() {
    let scene = Scene::new();
    let path = "/api/v1/settings/reserved-names";
    let break_it = || {
        scene.app.sql(
            "INSERT INTO resources (kind, key, body, etag, created_at, updated_at)
             VALUES ('settings', 'reserved-names', '{\"names\":[\"intranet\"],\"more\":1}', 'x', 0, 0)
             ON CONFLICT (kind, key) DO UPDATE SET body = excluded.body",
        );
    };
    break_it();
    let problem = scene.get(path).await;
    let problem = problem.problem(500, "unreadable-document");
    let detail = problem["detail"].as_str().unwrap();
    assert!(detail.contains("PUT replaces it"), "{detail}");
    assert!(
        !detail.contains("intranet"),
        "the document is public, a broken one may not be"
    );
    let names = json!({"names": ["wiki"]});
    let send = |method, query: &str, body| {
        let path = format!("{path}{query}");
        let scene = &scene;
        async move { scene.send(method, &path, &[], body).await }
    };
    // What is lost is in the answer to a dry run, which only an admin gets.
    let dry = send(Method::PUT, "?dry_run=true", Some(&names)).await;
    assert_eq!(dry.status, 200, "{}", dry.text());
    assert_eq!(
        dry.json()["diff"],
        json!([
            {"pointer": "/names", "before": ["intranet"], "after": ["wiki"]},
            {"pointer": "/more", "before": 1},
        ])
    );
    let put = send(Method::PUT, "", Some(&names)).await;
    assert_eq!(put.status, 200, "{}", put.text());
    assert_eq!(scene.get(path).await.json()["names"], json!(["wiki"]));
    break_it();
    assert_eq!(send(Method::DELETE, "", None).await.status, 200);
    scene.get(path).await.assert_problem(404, "not-found");
    // A list that only breaks a rule of today is shown and written as ever.
    let listed = json!({"names": ["intranet", "www"]});
    let put = send(Method::PUT, "", Some(&listed)).await;
    assert_eq!(put.status, 201, "{}", put.text());
    assert_eq!(scene.get(path).await.json()["names"], listed["names"]);
}

/// SF50: the names a deleted account leaves are listed without an owner, and an admin can release them too.
#[tokio::test]
async fn an_admin_releases_the_name_of_a_deleted_account() {
    let mut scene = Scene::new();
    scene.app = scene.app.hosting_on();
    let _zone = scene.put_ok(ORG, &json!({})).await;
    scene.site("example.org", "garden", Visibility::Internal);
    scene.publish("example.org", "garden");
    // Never published: its name is free at once.
    scene.site("example.org", "shed", Visibility::Internal);
    let gone = scene.delete("/api/v1/admin/users/alice").await;
    assert_eq!(gone.status, 200, "{}", gone.text());
    let held = scene.get(&format!("{ORG}/held-names")).await.json();
    assert_eq!(held["held_names"].as_array().unwrap().len(), 1);
    let entry = &held["held_names"][0];
    assert_eq!(entry["address"], "garden.example.org");
    assert_eq!(entry.get("owner"), None);
    let released = scene.delete(&format!("{ORG}/held-names/garden")).await;
    assert_eq!(released.status, 200, "{}", released.text());
    assert_eq!(&released.json()["released"], entry);
    assert_eq!(scene.releases(), ["site-name garden.example.org"]);
    assert_eq!(
        scene.get(&format!("{ORG}/held-names")).await.json(),
        json!({"held_names": []})
    );
}

/// SF50: a service account is not deleted while it has sites; the answer lists them, also in a dry run.
#[tokio::test]
async fn a_service_account_with_sites_is_not_deleted() {
    const DEPLOY: &str = "/api/v1/admin/service-accounts/deploy";
    let scene = Scene::new();
    let _zone = scene.put_ok(ORG, &json!({})).await;
    let db = &scene.app.db;
    let login = stuffcloud_core::account::Login::parse("deploy").unwrap();
    let ctx = WriteContext {
        now: EPOCH,
        actor: None,
        dry_run: false,
    };
    let none = stuffcloud_db::Preconditions::default();
    let _ = db
        .put_service_account(&login, Role::User, &none, &ctx)
        .unwrap();
    let scopes = stuffcloud_core::scope::Scopes::parse(["sites:write"]).unwrap();
    let zone = Domain::parse("example.org").unwrap();
    let name = Subdomain::parse("garden").unwrap();
    let created = db
        .create_site(
            &NewSite {
                zone: &zone,
                name: SiteName::Chosen(&name),
                visibility: Visibility::Internal,
                app_host: "app.example.com",
            },
            &SiteHost::Token {
                user_id: db.service_account(&login).unwrap().unwrap().id,
                scopes: &scopes,
            },
            &ctx,
        )
        .unwrap();
    assert!(matches!(created, SiteCreation::Created { .. }));
    for path in [format!("{DEPLOY}?dry_run=true"), DEPLOY.to_owned()] {
        let refused = scene.delete(&path).await;
        assert_eq!(
            refused.problem(409, "stranded-sites")["affected_sites"],
            json!({
                "total": 1,
                "sites": [{
                    "address": "garden.example.org",
                    "zone": "example.org",
                    "name": "garden",
                    "visibility": "internal",
                    "reason": "account_deleted",
                }],
            })
        );
    }
    assert_eq!(scene.get(DEPLOY).await.status, 200);
    // #527: the site goes and leaves files. This app has no directory for them, so nobody would delete them.
    crate::hosted::tamper(&scene.app, "UPDATE sites SET state = 'published'");
    crate::common::delete_site(db, &zone, &name, &ctx);
    for path in [format!("{DEPLOY}?dry_run=true"), DEPLOY.to_owned()] {
        let refused = scene.delete(&path).await;
        refused.assert_problem(409, "site-files-remain");
    }
    assert_eq!(scene.get(DEPLOY).await.status, 200);
    let removal = db.site_removals(0, 9).unwrap().remove(0);
    assert!(db.removal_done(removal.id).unwrap());
    assert_eq!(scene.delete(DEPLOY).await.status, 200);
    scene.get(DEPLOY).await.assert_problem(404, "not-found");
}

/// SF53: a former address of the app is released like a held name, but only with a confirmation of its own; the address
/// it has now never.
#[tokio::test]
async fn an_admin_releases_a_former_address_of_the_app_on_purpose() {
    let scene = Scene::new();
    let _zone = scene.put_ok(ORG, &json!({})).await;
    let _zone = scene.put_ok(COM, &json!({})).await;
    let db = &scene.app.db;
    db.hold_app_address("old.example.org", EPOCH).unwrap();
    db.hold_app_address("app.example.com", EPOCH).unwrap();
    let old = format!("{ORG}/held-names/old");
    let held = scene.get(&format!("{ORG}/held-names")).await.json();
    let entry = &held["held_names"][0];
    assert_eq!(entry["former_app"], json!(["old.example.org"]));
    assert_eq!(entry.get("owner"), None);
    for query in ["", "?dry_run=true", "?former_app=false"] {
        let refused = scene.delete(&format!("{old}{query}")).await;
        let problem = refused.problem(409, "former-app-address");
        let detail = problem["detail"].as_str().unwrap();
        assert!(
            detail.contains("saved passwords of the old app"),
            "{detail}"
        );
    }
    let dry = scene
        .delete(&format!("{old}?former_app=true&dry_run=true"))
        .await;
    assert_eq!(dry.json(), json!({"dry_run": true, "released": entry}));
    assert_eq!(scene.releases(), [""; 0]);
    let done = scene.delete(&format!("{old}?former_app=true")).await;
    assert_eq!(done.json(), json!({"dry_run": false, "released": entry}));
    assert_eq!(scene.releases(), ["app-address old.example.org"]);
    let meta = &scene.get(ORG).await.json()["meta"];
    assert_eq!(meta["derived_names"], json!([]));

    let own = format!("{COM}/held-names/app?former_app=true");
    let refused = scene.delete(&own).await;
    assert_eq!(
        refused.problem(409, "conflict")["detail"],
        "this app is at app.example.com; the address it has is never released"
    );
    scene
        .delete(&format!("{old}?former=true"))
        .await
        .assert_problem(400, "bad-request");
}
