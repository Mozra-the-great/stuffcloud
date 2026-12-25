//! Tests of [`crate::zones`].

use stuffcloud_core::account::Login;
use stuffcloud_core::etag::Condition;
use stuffcloud_core::hosting::Visibility;
use stuffcloud_core::session::UserKind;
use stuffcloud_core::subdomain::Subdomain;

use super::*;
use crate::sites::{MAX_LISTED_SITES, NewSite, SiteCreation, SiteHost, SiteName, Whose};
use crate::store::{Document, PutOutcome};

const NOW: i64 = 1_800_000_000_000;

fn db() -> (tempfile::TempDir, Database) {
    let dir = tempfile::tempdir().unwrap();
    let db = Database::open(&dir.path().join("zones.sqlite3")).unwrap();
    let _ = db.migrate().unwrap();
    (dir, db)
}

fn domain(text: &str) -> Domain {
    Domain::parse(text).unwrap()
}

fn ctx(now: i64, dry_run: bool) -> WriteContext {
    WriteContext {
        now,
        actor: Some("user:1/session".to_owned()),
        dry_run,
    }
}

fn user(db: &Database, login: &str) -> i64 {
    db.create_user(login, UserKind::Person, Role::User, None, 1)
        .unwrap()
        .id
}

fn texts(names: &[&str]) -> Vec<String> {
    names.iter().map(|name| (*name).to_owned()).collect()
}

fn put(db: &Database, key: &str, zone: &Zone) -> ZoneWrite {
    db.put_zone(
        &domain(key),
        zone,
        None,
        &Preconditions::default(),
        &ctx(NOW, false),
    )
    .unwrap()
}

fn written(outcome: ZoneWrite) -> Written {
    match outcome {
        ZoneWrite::Written(written) => *written,
        _ => panic!("the write was refused"),
    }
}

/// The reason, address and visibility of every listed site.
fn listed(found: &StrandedSites) -> Vec<(Stranding, &str, Visibility)> {
    assert_eq!(found.sites.len(), found.total);
    found
        .sites
        .iter()
        .map(|entry| {
            (
                entry.reason,
                entry.site.address.as_str(),
                entry.site.visibility,
            )
        })
        .collect()
}

fn stranded_by(outcome: ZoneWrite) -> StrandedSites {
    match outcome {
        ZoneWrite::Stranded(found) => found,
        _ => panic!("not refused for its sites"),
    }
}

fn site(db: &Database, key: &str, name: &str, owner: i64, visibility: Visibility) {
    let outcome = db
        .create_site(
            &NewSite {
                zone: &domain(key),
                name: SiteName::Chosen(&Subdomain::parse(name).unwrap()),
                visibility,
                app_host: "app.example.net",
            },
            &SiteHost::Session { user_id: owner },
            &ctx(NOW, false),
        )
        .unwrap();
    assert!(matches!(outcome, SiteCreation::Created { .. }), "{name}");
}

fn full() -> Zone {
    Zone {
        sub_level: Some("web".to_owned()),
        enabled: false,
        hosting_roles: vec![Role::Admin, Role::User],
        hosting_accounts: Some(texts(&["bob", "alice"])),
        anonymous_hosting: true,
        public_sites: true,
        reserved_names: texts(&["vault", "auth"]),
        interstitial: false,
        dns_provider: Some("example-dns".to_owned()),
    }
}

/// The rows of the audit log about zones: action, key and actor.
fn log(db: &Database) -> Vec<(String, String, Option<String>)> {
    db.audit_log()
        .unwrap()
        .into_iter()
        .filter(|row| row.kind == ZONE_KIND)
        .map(|row| {
            assert_eq!(row.category, "resource");
            (row.action, row.key, row.actor)
        })
        .collect()
}

fn actions(db: &Database) -> Vec<String> {
    log(db).into_iter().map(|(action, _, _)| action).collect()
}

#[test]
fn every_setting_is_stored_and_read_back() {
    let (_dir, db) = db();
    let _ = (user(&db, "alice"), user(&db, "bob"));
    assert_eq!(db.zone(&domain("example.com")).unwrap(), None);
    let created = written(put(&db, "example.com", &full()));
    assert_eq!(created.change, Change::Created);
    assert_eq!(created.previous, None);
    assert!(!created.repaired && !created.current.managed);
    let read = db.zone(&domain("example.com")).unwrap().unwrap();
    assert_eq!(read.domain, domain("example.com"));
    assert_eq!(read.zone, full().canonical());
    assert_eq!(read.stored, created.current);
    assert_eq!(read.stored.body, canonical(&full().canonical()));
    assert_eq!(
        read.stored.etag,
        etag_for("zone", "example.com", &read.stored.body)
    );
    assert_eq!(read.site_base(), "web.example.com");
    assert_eq!((read.stored.created_at, read.stored.updated_at), (NOW, NOW));

    // Each field is written and compared on its own.
    let base = Zone::default();
    assert_eq!(
        written(put(&db, "example.com", &base)).change,
        Change::Updated
    );
    let full = full();
    for changed in [
        Zone {
            sub_level: full.sub_level.clone(),
            ..base.clone()
        },
        Zone {
            enabled: false,
            ..base.clone()
        },
        Zone {
            hosting_roles: Vec::new(),
            ..base.clone()
        },
        Zone {
            hosting_accounts: Some(Vec::new()),
            ..base.clone()
        },
        Zone {
            hosting_accounts: Some(texts(&["alice"])),
            ..base.clone()
        },
        Zone {
            anonymous_hosting: true,
            ..base.clone()
        },
        Zone {
            public_sites: true,
            ..base.clone()
        },
        Zone {
            reserved_names: texts(&["wiki"]),
            ..base.clone()
        },
        Zone {
            interstitial: false,
            ..base.clone()
        },
        Zone {
            dns_provider: full.dns_provider.clone(),
            ..base.clone()
        },
    ] {
        assert_eq!(
            written(put(&db, "example.com", &changed)).change,
            Change::Updated
        );
        assert_eq!(
            db.zone(&domain("example.com")).unwrap().unwrap().zone,
            changed
        );
        assert_eq!(
            written(put(&db, "example.com", &base)).change,
            Change::Updated
        );
        assert_eq!(db.zone(&domain("example.com")).unwrap().unwrap().zone, base);
    }
}

#[test]
fn a_repeated_write_changes_nothing() {
    let (_dir, db) = db();
    let _ = (user(&db, "alice"), user(&db, "bob"));
    let key = domain("example.com");
    let write = |zone: &Zone, now, dry_run| {
        written(
            db.put_zone(
                &key,
                zone,
                None,
                &Preconditions::default(),
                &ctx(now, dry_run),
            )
            .unwrap(),
        )
    };
    let planned = write(&full(), NOW, true);
    assert_eq!(planned.change, Change::Created);
    assert_eq!(db.zone(&key).unwrap(), None, "a dry run");
    assert_eq!(log(&db), []);
    let created = write(&full(), NOW, false);
    assert_eq!(created.current.etag, planned.current.etag);
    // The same settings, in the stored order and in another one.
    for same in [full(), full().canonical()] {
        let again = write(&same, NOW + 5, false);
        assert_eq!(again.change, Change::Unchanged);
        assert_eq!(again.previous.as_ref(), Some(&created.current));
        assert_eq!(again.current, created.current);
    }
    assert_eq!(actions(&db), ["created"]);

    let on = Zone {
        enabled: true,
        ..full()
    };
    let planned = write(&on, NOW + 6, true);
    assert_eq!(planned.change, Change::Updated);
    assert_eq!(db.zone(&key).unwrap().unwrap().stored, created.current);
    let updated = write(&on, NOW + 7, false);
    assert_eq!(updated.previous, Some(created.current.clone()));
    assert_eq!(updated.current.id, created.current.id);
    assert_ne!(updated.current.etag, created.current.etag);
    assert_eq!(
        (updated.current.created_at, updated.current.updated_at),
        (NOW, NOW + 7)
    );
    assert_eq!(
        log(&db)[1],
        (
            "updated".to_owned(),
            "example.com".to_owned(),
            Some("user:1/session".to_owned())
        )
    );
}

#[test]
fn preconditions_are_those_of_every_resource() {
    let (_dir, db) = db();
    let key = domain("example.com");
    let with = |if_match: Option<&str>, if_none_match: Option<&str>| Preconditions {
        if_match: if_match.map(|text| Condition::parse(text).unwrap()),
        if_none_match: if_none_match.map(|text| Condition::parse(text).unwrap()),
    };
    let write = |preconditions: &Preconditions| {
        db.put_zone(
            &key,
            &Zone::default(),
            None,
            preconditions,
            &ctx(NOW, false),
        )
        .unwrap()
    };
    assert_eq!(write(&with(Some("*"), None)), ZoneWrite::PreconditionFailed);
    let created = written(write(&with(None, Some("*"))));
    assert_eq!(write(&with(None, Some("*"))), ZoneWrite::PreconditionFailed);
    assert_eq!(
        write(&with(Some("\"stale\""), None)),
        ZoneWrite::PreconditionFailed
    );
    let tag = format!("\"{}\"", created.current.etag);
    assert_eq!(
        written(write(&with(Some(&tag), None))).change,
        Change::Unchanged
    );
    let delete = |preconditions: &Preconditions| {
        db.delete_zone(&key, preconditions, &ctx(NOW, false))
            .unwrap()
    };
    assert_eq!(
        delete(&with(Some("\"stale\""), None)),
        ZoneDelete::PreconditionFailed
    );
    assert_eq!(
        delete(&with(Some(&tag), None)),
        ZoneDelete::Deleted(Box::new(created.current))
    );
    assert_eq!(delete(&with(None, None)), ZoneDelete::NotFound);
    assert_eq!(actions(&db), ["created", "deleted"]);
}

#[test]
fn a_dry_run_deletes_nothing() {
    let (_dir, db) = db();
    let created = written(put(&db, "example.com", &full_without_accounts()));
    let outcome = db
        .delete_zone(
            &domain("example.com"),
            &Preconditions::default(),
            &ctx(NOW, true),
        )
        .unwrap();
    assert_eq!(outcome, ZoneDelete::Deleted(Box::new(created.current)));
    assert!(db.zone(&domain("example.com")).unwrap().is_some());
    assert_eq!(actions(&db), ["created"]);
}

fn full_without_accounts() -> Zone {
    Zone {
        hosting_accounts: None,
        ..full()
    }
}

#[test]
fn the_mark_managed_as_code_follows_its_parameter() {
    let (_dir, db) = db();
    let key = domain("example.com");
    let write = |zone: &Zone, managed| {
        written(
            db.put_zone(
                &key,
                zone,
                managed,
                &Preconditions::default(),
                &ctx(NOW, false),
            )
            .unwrap(),
        )
    };
    let zone = Zone::default();
    let created = write(&zone, Some(true));
    assert!(created.current.managed);
    assert_eq!(write(&zone, None).change, Change::Unchanged);
    assert_eq!(write(&zone, Some(true)).change, Change::Unchanged);
    let off = Zone {
        enabled: false,
        ..zone.clone()
    };
    assert!(write(&off, None).current.managed, "kept");
    let cleared = write(&off, Some(false));
    assert_eq!(cleared.change, Change::Updated);
    assert!(!cleared.current.managed);
    assert_eq!(cleared.current.etag, cleared.previous.unwrap().etag);
    let _set = write(&zone, Some(true));
    let _deleted = db
        .delete_zone(&key, &Preconditions::default(), &ctx(NOW, false))
        .unwrap();
    assert_eq!(
        actions(&db),
        [
            "created",
            "managed.set",
            "updated",
            "managed.cleared",
            "updated",
            "managed.set",
            "deleted",
            "managed.cleared",
        ]
    );
}

#[test]
fn no_two_zones_have_the_same_site_base() {
    let (_dir, db) = db();
    let web = Zone {
        sub_level: Some("web".to_owned()),
        ..Zone::default()
    };
    let _ = written(put(&db, "example.org", &web));
    assert_eq!(
        put(&db, "web.example.org", &Zone::default()),
        ZoneWrite::BaseTaken("example.org".to_owned())
    );
    // Not the same one: nested, or next to it.
    let _ = written(put(&db, "sub.web.example.org", &Zone::default()));
    let _ = written(put(&db, "example.com", &web));
    // The other way round, by a new sub-level.
    let _ = written(put(&db, "docs.example.org", &Zone::default()));
    assert_eq!(
        put(
            &db,
            "example.org",
            &Zone {
                sub_level: Some("docs".to_owned()),
                ..Zone::default()
            }
        ),
        ZoneWrite::BaseTaken("docs.example.org".to_owned())
    );
    let domains: Vec<String> = db
        .zones()
        .unwrap()
        .iter()
        .map(|zone| zone.domain.to_string())
        .collect();
    assert_eq!(
        domains,
        [
            "docs.example.org",
            "example.com",
            "example.org",
            "sub.web.example.org"
        ]
    );
    // The table refuses it as well.
    let refused = db.lock().unwrap().execute(
        "UPDATE zones SET sub_level = 'docs' WHERE dns_name = 'example.org'",
        [],
    );
    assert!(refused.is_err());
}

#[test]
fn the_allow_list_names_accounts_that_exist() {
    let (_dir, db) = db();
    let _alice = user(&db, "alice");
    let zone = |logins: &[&str]| Zone {
        hosting_accounts: Some(texts(logins)),
        ..Zone::default()
    };
    assert_eq!(
        put(&db, "example.com", &zone(&["nobody", "alice", "ghost"])),
        ZoneWrite::UnknownAccounts(texts(&["ghost", "nobody"]))
    );
    assert_eq!(db.zone(&domain("example.com")).unwrap(), None);
    let _ = written(put(&db, "example.com", &zone(&["alice"])));
}

/// The list holds accounts: one that goes leaves it, the list stays a list, and somebody who gets the
/// login name later is not on it.
#[test]
fn a_deleted_account_leaves_the_allow_list() {
    let (_dir, db) = db();
    let login = Login::parse("deploy").unwrap();
    let make = || {
        let _ = db
            .put_service_account(
                &login,
                Role::User,
                &Preconditions::default(),
                &ctx(NOW, false),
            )
            .unwrap();
    };
    make();
    let only = Zone {
        hosting_accounts: Some(texts(&["deploy"])),
        ..Zone::default()
    };
    let before = written(put(&db, "example.com", &only)).current;
    let _ = db
        .delete_service_account(
            &login,
            &Preconditions::default(),
            crate::SiteFiles::Go,
            &ctx(NOW, false),
        )
        .unwrap();
    make();
    let after = db.zone(&domain("example.com")).unwrap().unwrap();
    assert_eq!(after.zone.hosting_accounts, Some(Vec::new()));
    assert_ne!(after.stored.etag, before.etag);
    let again = db.service_account(&login).unwrap().unwrap();
    assert_eq!(
        db.may_host(
            &domain("example.com"),
            &SiteHost::Session { user_id: again.id },
            Visibility::Internal
        )
        .unwrap()
        .unwrap()
        .unwrap_err()
        .code(),
        "service_session"
    );
}

#[test]
fn a_new_sub_level_strands_every_site() {
    let (_dir, db) = db();
    let owner = user(&db, "alice");
    let _ = written(put(&db, "example.org", &Zone::default()));
    let moved = Zone {
        sub_level: Some("web".to_owned()),
        ..Zone::default()
    };
    site(&db, "example.org", "notes", owner, Visibility::Internal);
    site(&db, "example.org", "garden", owner, Visibility::Internal);
    let found = stranded_by(put(&db, "example.org", &moved));
    assert_eq!(
        listed(&found),
        [
            (
                Stranding::SubLevel,
                "garden.example.org",
                Visibility::Internal
            ),
            (
                Stranding::SubLevel,
                "notes.example.org",
                Visibility::Internal
            ),
        ]
    );
    assert_eq!(found.sites[0].site.zone, "example.org");
    assert_eq!(found.sites[0].site.name, "garden");
    // A dry run says the same.
    let planned = db
        .put_zone(
            &domain("example.org"),
            &moved,
            None,
            &Preconditions::default(),
            &ctx(NOW, true),
        )
        .unwrap();
    assert_eq!(stranded_by(planned), found);
    assert_eq!(actions(&db), ["created"]);
    for name in ["notes", "garden"] {
        let name = Subdomain::parse(name).unwrap();
        let deleted =
            crate::tests::delete_site(&db, &domain("example.org"), &name, &ctx(NOW, false));
        assert!(deleted.is_some());
    }
    assert_eq!(
        written(put(&db, "example.org", &moved)).change,
        Change::Updated
    );
}

#[test]
fn public_sites_stay_allowed_while_there_are_some() {
    let (_dir, db) = db();
    let owner = user(&db, "alice");
    let public = Zone {
        public_sites: true,
        ..Zone::default()
    };
    for key in ["example.org", "example.com"] {
        let _ = written(put(&db, key, &public));
    }
    site(&db, "example.org", "notes", owner, Visibility::Internal);
    assert_eq!(
        written(put(&db, "example.org", &Zone::default())).change,
        Change::Updated,
        "an internal site is not in the way"
    );
    let _ = written(put(&db, "example.org", &public));
    site(&db, "example.org", "garden", owner, Visibility::Public);
    site(&db, "example.com", "other", owner, Visibility::Public);
    assert_eq!(
        listed(&stranded_by(put(&db, "example.org", &Zone::default()))),
        [(
            Stranding::PublicSites,
            "garden.example.org",
            Visibility::Public
        )]
    );
}

#[test]
fn a_name_in_use_is_not_reserved() {
    let (_dir, db) = db();
    let owner = user(&db, "alice");
    for key in ["example.org", "example.com"] {
        let _ = written(put(&db, key, &Zone::default()));
    }
    site(&db, "example.org", "notes", owner, Visibility::Internal);
    let reserving = Zone {
        reserved_names: texts(&["vault", "notes"]),
        ..Zone::default()
    };
    assert_eq!(
        listed(&stranded_by(put(&db, "example.org", &reserving))),
        [(
            Stranding::ReservedName,
            "notes.example.org",
            Visibility::Internal
        )]
    );
    assert_eq!(
        written(put(&db, "example.com", &reserving)).change,
        Change::Updated,
        "the site is in another zone"
    );
}

/// The instance-wide list is a settings group; it goes through the generic store.
#[test]
fn a_name_in_use_is_not_reserved_for_the_instance() {
    let (_dir, db) = db();
    let owner = user(&db, "alice");
    for key in ["example.org", "example.com"] {
        let _ = written(put(&db, key, &Zone::default()));
        site(&db, key, "notes", owner, Visibility::Internal);
    }
    let write = |key: &str, body: &str, dry_run| {
        db.put_document(
            "settings",
            key,
            &Document {
                body,
                secrets: &[],
                managed: None,
            },
            &Preconditions::default(),
            &ctx(NOW, dry_run),
        )
        .unwrap()
    };
    let body = r#"{"names":["vault","notes"]}"#;
    for dry_run in [true, false] {
        let PutOutcome::Stranded(found) = write("reserved-names", body, dry_run) else {
            panic!("the names were reserved");
        };
        assert_eq!(
            listed(&found),
            [
                (
                    Stranding::ReservedName,
                    "notes.example.com",
                    Visibility::Internal
                ),
                (
                    Stranding::ReservedName,
                    "notes.example.org",
                    Visibility::Internal
                ),
            ]
        );
    }
    assert!(db.get("settings", "reserved-names").unwrap().is_none());
    // Another name, another group and a body that is no such document pass.
    for (key, body) in [
        ("reserved-names", r#"{"names":["vault"]}"#),
        ("other", body),
        ("reserved-names", r#"{"names":"notes"}"#),
    ] {
        assert!(matches!(write(key, body, false), PutOutcome::Written(_)));
    }
}

#[test]
fn a_zone_does_not_take_the_address_of_a_site() {
    let (_dir, db) = db();
    let owner = user(&db, "alice");
    let _ = written(put(&db, "example.org", &Zone::default()));
    site(&db, "example.org", "garden", owner, Visibility::Internal);
    let expected = [(
        Stranding::NestedZone,
        "garden.example.org",
        Visibility::Internal,
    )];
    let below = |label: &str| Zone {
        sub_level: Some(label.to_owned()),
        ..Zone::default()
    };
    // The address itself, by domain or by sub-level, and below it.
    for (key, zone) in [
        ("garden.example.org", Zone::default()),
        ("garden.example.org", below("deep")),
        ("a.garden.example.org", Zone::default()),
    ] {
        assert_eq!(
            listed(&stranded_by(put(&db, key, &zone))),
            expected,
            "{key}"
        );
    }
    // Next to it is fine, and so is a change of that zone that keeps its base.
    let _ = written(put(&db, "shed.example.org", &Zone::default()));
    let off = Zone {
        enabled: false,
        ..Zone::default()
    };
    assert_eq!(
        written(put(&db, "shed.example.org", &off)).change,
        Change::Updated
    );
}

#[test]
fn every_reason_is_listed_at_once() {
    let (_dir, db) = db();
    let owner = user(&db, "alice");
    let public = Zone {
        public_sites: true,
        ..Zone::default()
    };
    let _ = written(put(&db, "example.org", &public));
    let _ = written(put(&db, "deep.example.org", &Zone::default()));
    site(
        &db,
        "deep.example.org",
        "garden",
        owner,
        Visibility::Internal,
    );
    let _ = written(put(&db, "x.garden.example.org", &public));
    site(
        &db,
        "x.garden.example.org",
        "notes",
        owner,
        Visibility::Public,
    );
    let changed = Zone {
        sub_level: Some("web".to_owned()),
        reserved_names: texts(&["notes"]),
        ..Zone::default()
    };
    assert_eq!(
        listed(&stranded_by(put(&db, "x.garden.example.org", &changed)))
            .into_iter()
            .map(|(reason, _, _)| reason)
            .collect::<Vec<_>>(),
        [
            Stranding::SubLevel,
            Stranding::PublicSites,
            Stranding::ReservedName
        ]
    );
}

#[test]
fn a_long_list_is_cut_and_counted() {
    let (_dir, db) = db();
    // One account cannot have that many.
    let owners = [user(&db, "alice"), user(&db, "bob")];
    let _ = written(put(&db, "example.org", &Zone::default()));
    let moved = Zone {
        sub_level: Some("web".to_owned()),
        ..Zone::default()
    };
    for index in 0..=MAX_LISTED_SITES {
        let owner = owners[index % 2];
        site(
            &db,
            "example.org",
            &format!("site{index:03}"),
            owner,
            Visibility::Internal,
        );
        let found = stranded_by(put(&db, "example.org", &moved));
        assert_eq!(found.total, index + 1);
        assert_eq!(found.sites.len(), found.total.min(100));
    }
}

#[test]
fn a_zone_with_sites_is_not_deleted_but_switched_off() {
    let (_dir, db) = db();
    let owner = user(&db, "alice");
    let _ = written(put(&db, "example.org", &Zone::default()));
    site(&db, "example.org", "garden", owner, Visibility::Internal);
    let delete = || {
        db.delete_zone(
            &domain("example.org"),
            &Preconditions::default(),
            &ctx(NOW, false),
        )
        .unwrap()
    };
    let ZoneDelete::Stranded(found) = delete() else {
        panic!("the zone was deleted under its site");
    };
    assert_eq!(
        listed(&found),
        [(
            Stranding::ZoneDeleted,
            "garden.example.org",
            Visibility::Internal
        )]
    );
    // Off, and nobody may host any more: allowed, the site stays.
    let off = Zone {
        enabled: false,
        hosting_roles: Vec::new(),
        ..Zone::default()
    };
    assert_eq!(
        written(put(&db, "example.org", &off)).change,
        Change::Updated
    );
    let garden = Subdomain::parse("garden").unwrap();
    assert!(
        db.site(&domain("example.org"), &garden, Whose::Everybody)
            .unwrap()
            .is_some()
    );
    // The table refuses it as well.
    assert!(db.lock().unwrap().execute("DELETE FROM zones", []).is_err());
}

/// What somebody wrote into the file by hand is shown as it is and repaired by the right document; what is
/// impossible is an error.
#[test]
fn rows_changed_outside_the_app() {
    let (_dir, db) = db();
    let key = domain("example.org");
    let created = written(put(&db, "example.org", &Zone::default())).current;
    let run = |sql: &str| {
        let _rows = db.lock().unwrap().execute(sql, []).unwrap();
    };
    run("UPDATE zones SET public_sites = 1");
    let read = db.zone(&key).unwrap().unwrap();
    assert!(read.zone.public_sites);
    assert_ne!(read.stored.etag, created.etag);
    let repaired = written(put(&db, "example.org", &Zone::default()));
    assert_eq!(repaired.change, Change::Updated);
    assert_eq!(repaired.current.etag, created.etag);
    run("UPDATE zones SET hosting_roles = 'user root'");
    assert!(matches!(
        db.zone(&key),
        Err(DbError::Corrupt("a zone names an unknown role"))
    ));
    run("UPDATE zones SET hosting_roles = 'user', dns_name = 'Example'");
    assert!(matches!(
        db.zones(),
        Err(DbError::Corrupt("the key of a zone is no domain"))
    ));
}
