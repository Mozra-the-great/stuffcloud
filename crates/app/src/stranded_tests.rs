//! Tests of [`crate::stranded`].

use serde_json::json;
use stuffcloud_core::Subdomain;
use stuffcloud_core::lifetime::{Lifetime, Preset};
use stuffcloud_core::session::{Role, UserKind};
use stuffcloud_core::zone::{Domain, Zone};
use stuffcloud_db::{
    AffectedSite, Change, ListedSite, NewSite, Preconditions, SiteCreation, SiteHost, SiteName,
    SiteOwner, SiteStep, SiteUsage, Whose, WriteContext, ZoneWrite,
};

use super::*;
use crate::cli::problem_text;

fn affected(name: &str, visibility: Visibility, reason: Stranding) -> AffectedSite {
    AffectedSite {
        site: ListedSite {
            zone: "example.org".to_owned(),
            name: name.to_owned(),
            address: format!("{name}.example.org"),
            visibility,
        },
        reason,
    }
}

#[test]
fn the_answer_lists_the_sites() {
    let one = StrandedSites {
        sites: vec![affected(
            "garden",
            Visibility::Public,
            Stranding::PublicSites,
        )],
        total: 1,
    };
    let body = serde_json::to_value(stranded(one).body()).unwrap();
    assert_eq!(
        body["detail"],
        "1 site is in the way of this change; nothing was written"
    );
    assert_eq!(body["status"], 409);
    assert_eq!(
        body["affected_sites"],
        json!({
            "total": 1,
            "sites": [{
                "address": "garden.example.org",
                "zone": "example.org",
                "name": "garden",
                "visibility": "public",
                "reason": "public_sites",
            }],
        })
    );
}

/// Every reason has a word for the API and one for the operator.
#[test]
fn every_reason_is_said() {
    let table = [
        (Stranding::SubLevel, "sub_level", "its address would change"),
        (Stranding::PublicSites, "public_sites", "it is public"),
        (
            Stranding::ReservedName,
            "reserved_name",
            "its name would be reserved",
        ),
        (
            Stranding::NestedZone,
            "nested_zone",
            "a zone would take its address",
        ),
        (
            Stranding::ZoneDeleted,
            "zone_deleted",
            "its zone would be gone",
        ),
        (
            Stranding::AppAddress,
            "app_address",
            "the app has its address",
        ),
        (
            Stranding::AccountDeleted,
            "account_deleted",
            "its account would be gone",
        ),
    ];
    for (reason, word, text) in table {
        let found = StrandedSites {
            sites: vec![affected("garden", Visibility::Internal, reason)],
            total: 1,
        };
        let sites = AffectedSites::from(found.clone());
        assert_eq!(
            serde_json::to_value(&sites).unwrap()["sites"][0]["reason"],
            word
        );
        assert_eq!(
            sites.lines(),
            [format!("garden.example.org (internal): {text}")]
        );
    }
}

#[test]
fn the_operator_reads_how_many_are_not_listed() {
    let found = StrandedSites {
        sites: vec![
            affected("garden", Visibility::Internal, Stranding::SubLevel),
            affected("shed", Visibility::Public, Stranding::SubLevel),
        ],
        total: 5,
    };
    assert_eq!(
        problem_text(&stranded(found)),
        "Sites in the way (409): 5 sites are in the way of this change; nothing was written\n  \
         garden.example.org (internal): its address would change\n  \
         shed.example.org (public): its address would change\n  \
         and 3 more"
    );
}

/// The site `name` of the service account `login`, in the zone `example.org` that is made for it.
pub(crate) fn with_a_site_of_a_program(db: &Database, login: &str, name: &str) {
    let ctx = WriteContext {
        now: 1,
        actor: None,
        dry_run: false,
    };
    let zone = Domain::parse("example.org").unwrap();
    let _ = db
        .put_zone(
            &zone,
            &Zone::default(),
            None,
            &Preconditions::default(),
            &ctx,
        )
        .unwrap();
    let login = stuffcloud_core::account::Login::parse(login).unwrap();
    let scopes = stuffcloud_core::scope::Scopes::parse(["sites:write"]).unwrap();
    let created = db
        .create_site(
            &NewSite {
                zone: &zone,
                name: SiteName::Chosen(&Subdomain::parse(name).unwrap()),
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
}

/// A database whose zone `example.org` has the site `garden`.
pub(crate) fn with_a_site(db: &Database) {
    let owner = db
        .create_user("alice", UserKind::Person, Role::User, None, 1)
        .unwrap();
    let ctx = WriteContext {
        now: 1,
        actor: None,
        dry_run: false,
    };
    let zone = Domain::parse("example.org").unwrap();
    let written = db
        .put_zone(
            &zone,
            &Zone::default(),
            None,
            &Preconditions::default(),
            &ctx,
        )
        .unwrap();
    assert!(matches!(written, ZoneWrite::Written(_)));
    let site = db
        .create_site(
            &NewSite {
                zone: &zone,
                name: SiteName::Chosen(&Subdomain::parse("garden").unwrap()),
                visibility: Visibility::Internal,
                app_host: "app.example.net",
            },
            &SiteHost::Session { user_id: owner.id },
            &ctx,
        )
        .unwrap();
    assert!(matches!(site, SiteCreation::Created { .. }));
}

/// The site of [`with_a_site`], published.
pub(crate) fn with_a_published_site(db: &Database) {
    with_a_site(db);
    publish(
        db,
        &Domain::parse("example.org").unwrap(),
        &Subdomain::parse("garden").unwrap(),
        1,
    );
}

/// Deletes a site, whoever it is of.
pub(crate) fn delete(db: &Database, zone: &Domain, name: &Subdomain, ctx: &WriteContext) {
    let site = db.site(zone, name, Whose::Everybody).unwrap().unwrap();
    let step = db.delete_site(site.id, Whose::Everybody, ctx).unwrap();
    assert!(matches!(step, SiteStep::Done(Change::Deleted, _)));
}

/// Publishes the site of an account at `at`, for good.
pub(crate) fn publish(db: &Database, zone: &Domain, name: &Subdomain, at: i64) {
    let site = db.site(zone, name, Whose::Everybody).unwrap().unwrap();
    let owner = SiteOwner::Session {
        user_id: site.owner_id.unwrap(),
    };
    let ctx = WriteContext {
        now: at,
        actor: None,
        dry_run: false,
    };
    let draft = format!("{:032x}", site.id);
    let lifetime = Some(Lifetime::Preset(Preset::Permanent));
    for step in [
        db.start_version(site.id, &draft, &owner, &ctx),
        db.begin_publish(site.id, &draft, lifetime, &owner, &ctx),
        db.finish_publish(site.id, &draft, &SiteUsage::default(), &ctx),
    ] {
        assert!(matches!(step.unwrap(), SiteStep::Done(..)));
    }
}

#[test]
fn the_start_reports_settings_that_cannot_be_read() {
    let dir = tempfile::tempdir().unwrap();
    let db = Database::open(&dir.path().join("s.sqlite3")).unwrap();
    let _ = db.migrate().unwrap();
    assert_eq!(report_site_settings(&db), 0);
    let ctx = WriteContext {
        now: 1,
        actor: None,
        dry_run: false,
    };
    // #477: each broken group has its line, not only the first one.
    for (lines, group) in [(1, "lifetimes"), (2, "quotas"), (3, "reserved-names")] {
        let _ = db
            .put("settings", group, "{}", &Preconditions::default(), &ctx)
            .unwrap();
        assert_eq!(report_site_settings(&db), lines);
    }
    let empty = Database::open(&dir.path().join("empty.sqlite3")).unwrap();
    assert_eq!(report_site_settings(&empty), 1, "no tables at all");
}

#[test]
fn the_app_does_not_start_on_a_site() {
    let dir = tempfile::tempdir().unwrap();
    let db = Database::open(&dir.path().join("s.sqlite3")).unwrap();
    let _ = db.migrate().unwrap();
    with_a_site(&db);
    assert_eq!(check_app_address(&db, "shed.example.org"), Ok(()));
    assert_eq!(
        check_app_address(&db, "app.garden.example.org").unwrap_err(),
        "STUFFCLOUD_APP_URL: the host app.garden.example.org belongs to a site; use another address, or start with the old one and delete the site:\n  garden.example.org (internal): the app has its address"
    );
}
