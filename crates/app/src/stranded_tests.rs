//! Tests of [`crate::stranded`].

use serde_json::json;
use stuffcloud_core::Subdomain;
use stuffcloud_core::session::{Role, UserKind};
use stuffcloud_core::zone::{Domain, Zone};
use stuffcloud_db::{
    AffectedSite, ListedSite, NewSite, Preconditions, SiteCreation, SiteHost, SiteName,
    WriteContext, ZoneWrite,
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

/// #457: the start holds the address of the app, unless it is the one of a site.
#[test]
fn the_start_holds_the_address_of_the_app() {
    let dir = tempfile::tempdir().unwrap();
    let db = Database::open(&dir.path().join("s.sqlite3")).unwrap();
    let _ = db.migrate().unwrap();
    with_a_site(&db);
    assert_eq!(
        claim_app_address(&db, "garden.example.org", 5),
        Err(check_app_address(&db, "garden.example.org").unwrap_err())
    );
    assert_eq!(db.former_app_hosts("", 5).unwrap(), Vec::<String>::new());
    assert_eq!(claim_app_address(&db, "shed.example.org", 5), Ok(()));
    let held = |now| db.former_app_hosts("", now).unwrap();
    assert_eq!(held(5 + 90 * 86_400_000 - 1), ["shed.example.org"]);
    assert_eq!(held(5 + 90 * 86_400_000), Vec::<String>::new());
}

#[test]
fn the_start_reports_settings_that_cannot_be_read() {
    let dir = tempfile::tempdir().unwrap();
    let db = Database::open(&dir.path().join("s.sqlite3")).unwrap();
    let _ = db.migrate().unwrap();
    assert!(report_site_settings(&db));
    let ctx = WriteContext {
        now: 1,
        actor: None,
        dry_run: false,
    };
    let _ = db
        .put("settings", "quotas", "{}", &Preconditions::default(), &ctx)
        .unwrap();
    assert!(!report_site_settings(&db));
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
