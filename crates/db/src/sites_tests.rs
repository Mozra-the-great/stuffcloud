//! Tests of [`crate::sites`].

use proptest::prelude::*;
use stuffcloud_core::account::Login;
use stuffcloud_core::archive_settings::ArchiveSettings;
use stuffcloud_core::lifetime::{Lifetime, Preset};
use stuffcloud_core::policy::Denial;
use stuffcloud_core::session::{Role, UserKind};
use stuffcloud_core::text_settings::TextSettings;
use stuffcloud_core::zone::{NAME_HOLD_DAYS, Zone};

use super::*;
use crate::store::Preconditions;
use crate::tests::{delete_site, files_gone, publish};
use crate::tokens::ServiceDelete;
use crate::zones::ZoneWrite;

const NOW: i64 = 1_800_000_000_000;
const DAY: i64 = 86_400_000;
/// 90 days, written out a second time.
const HOLD: i64 = 7_776_000_000;
const APP: &str = "stuffing.example.org";

fn db() -> (tempfile::TempDir, Database) {
    let dir = tempfile::tempdir().unwrap();
    let db = crate::tests::migrated(&dir.path().join("sites.sqlite3"));
    (dir, db)
}

fn ctx(now: i64) -> WriteContext {
    WriteContext {
        now,
        actor: Some("user:1/session".to_owned()),
        dry_run: false,
    }
}

fn org() -> Domain {
    Domain::parse("example.org").unwrap()
}

fn label(text: &str) -> Subdomain {
    Subdomain::parse(text).unwrap()
}

fn user(db: &Database, login: &str, role: Role) -> SiteHost<'static> {
    let user = db
        .create_user(login, UserKind::Person, role, None, 1)
        .unwrap();
    SiteHost::Session { user_id: user.id }
}

fn put(db: &Database, domain: &str, zone: &Zone) {
    let outcome = db
        .put_zone(
            &Domain::parse(domain).unwrap(),
            zone,
            None,
            &Preconditions::default(),
            &ctx(NOW),
        )
        .unwrap();
    assert!(matches!(outcome, ZoneWrite::Written(_)));
}

fn create(
    db: &Database,
    name: SiteName<'_>,
    visibility: Visibility,
    host: &SiteHost<'_>,
    now: i64,
) -> SiteCreation {
    db.create_site(
        &NewSite {
            zone: &org(),
            name,
            visibility,
            app_host: APP,
        },
        host,
        &ctx(now),
    )
    .unwrap()
}

/// The account of a host that is one.
fn owner<'a>(host: &SiteHost<'a>) -> SiteOwner<'a> {
    match *host {
        SiteHost::Anonymous => panic!("nobody"),
        SiteHost::Session { user_id } => SiteOwner::Session { user_id },
        SiteHost::Token { user_id, scopes } => SiteOwner::Token { user_id, scopes },
    }
}

fn choose(db: &Database, name: &str, host: &SiteHost<'_>, now: i64) -> SiteCreation {
    create(
        db,
        SiteName::Chosen(&label(name)),
        Visibility::Internal,
        host,
        now,
    )
}

/// Publishes the site in time for its name to be held when it is deleted at [`NOW`] or later.
fn in_use(db: &Database, name: &str) {
    publish(db, &org(), &label(name), NOW - DAY);
}

/// Deletes the site `name` if there is one, and its files.
fn gone(db: &Database, name: &str, now: i64) -> Option<Site> {
    let site = delete_site(db, &org(), &label(name), &ctx(now));
    files_gone(db);
    site
}

fn created(outcome: SiteCreation) -> Site {
    match outcome {
        SiteCreation::Created { site, .. } => *site,
        _ => panic!("the site was refused"),
    }
}

/// The bytes that draw `name` (10 symbols of the alphabet of generated names).
fn drawing(name: &str) -> [u8; RANDOM_LEN] {
    let alphabet = stuffcloud_core::subdomain::RANDOM_ALPHABET;
    let bytes: Vec<u8> = name
        .bytes()
        .map(|byte| u8::try_from(alphabet.iter().position(|at| *at == byte).unwrap()).unwrap())
        .collect();
    bytes.try_into().unwrap()
}

/// What an anonymous client may do: internal at most, whatever the zone says.
fn anonymous_expected(
    enabled: bool,
    anonymous: bool,
    wants_public: bool,
) -> Result<HostingGrant, HostingDenial> {
    if !enabled {
        Err(HostingDenial::ZoneDisabled)
    } else if !anonymous {
        Err(HostingDenial::AnonymousNotAllowed)
    } else if wants_public {
        Err(HostingDenial::AnonymousPublic)
    } else {
        Ok(HostingGrant {
            permanent: false,
            javascript: false,
            public: false,
        })
    }
}

/// The policy matrix of H-02, through the database: every role and list, every setting of the zone and
/// both visibilities, against the rules written out a second time.
#[test]
fn who_may_host_what_in_a_stored_zone() {
    let (_dir, db) = db();
    let accounts: Vec<(SiteHost<'_>, &str, Role)> = [
        ("alice", Role::User),
        ("bob", Role::User),
        ("mod", Role::Moderator),
        ("boss", Role::Admin),
    ]
    .into_iter()
    .map(|(login, role)| (user(&db, login, role), login, role))
    .collect();
    let service = db
        .create_user("deploy", UserKind::Service, Role::User, None, 1)
        .unwrap()
        .id;
    let (write, read) = (
        Scopes::parse(["sites:write"]).unwrap(),
        Scopes::parse(["sites:read"]).unwrap(),
    );
    let mut callers: Vec<(SiteHost<'_>, &str, Role, Option<Denial>)> = accounts
        .iter()
        .map(|(host, login, role)| (*host, *login, *role, None))
        .collect();
    let token = |user_id, scopes| SiteHost::Token { user_id, scopes };
    callers.extend([
        (token(service, &write), "deploy", Role::User, None),
        (
            token(service, &read),
            "deploy",
            Role::User,
            Some(Denial::MissingScope),
        ),
        (
            SiteHost::Session { user_id: service },
            "deploy",
            Role::User,
            Some(Denial::ServiceSession),
        ),
    ]);
    let role_lists: [&[Role]; 5] = [
        &[],
        &[Role::User],
        &[Role::Moderator, Role::Admin],
        &[Role::Admin],
        &Role::ALL,
    ];
    let allow_lists: [Option<&[&str]>; 4] =
        [None, Some(&[]), Some(&["alice"]), Some(&["boss", "deploy"])];
    let mut decided = 0;
    for roles in role_lists {
        for list in allow_lists {
            for switches in 0..8_u8 {
                let [enabled, anonymous, public] = [1, 2, 4].map(|bit| switches & bit != 0);
                put(
                    &db,
                    "example.org",
                    &Zone {
                        enabled,
                        hosting_roles: roles.to_vec(),
                        hosting_accounts: list
                            .map(|logins| logins.iter().map(|l| (*l).to_owned()).collect()),
                        anonymous_hosting: anonymous,
                        public_sites: public,
                        ..Zone::default()
                    },
                );
                for visibility in Visibility::ALL {
                    let ask = |host: &SiteHost<'_>| {
                        db.may_host(&org(), host, visibility).unwrap().unwrap()
                    };
                    let wants_public = visibility == Visibility::Public;
                    assert_eq!(
                        ask(&SiteHost::Anonymous),
                        anonymous_expected(enabled, anonymous, wants_public)
                    );
                    for (host, login, role, matrix) in &callers {
                        let listed =
                            list.map_or_else(|| roles.contains(role), |list| list.contains(login));
                        let expected = if let Some(denial) = matrix {
                            Err(HostingDenial::Unauthorized(*denial))
                        } else if !enabled {
                            Err(HostingDenial::ZoneDisabled)
                        } else if !listed {
                            Err(HostingDenial::NotAllowedHere)
                        } else if wants_public && !public {
                            Err(HostingDenial::PublicNotAllowed)
                        } else {
                            Ok(HostingGrant {
                                permanent: true,
                                javascript: true,
                                public,
                            })
                        };
                        assert_eq!(ask(host), expected, "{login} {role:?} {list:?} {switches}");
                        decided += 1;
                    }
                }
            }
        }
    }
    assert_eq!(decided, 5 * 4 * 8 * 2 * 7);
}

#[test]
fn a_site_is_created_as_the_policy_says() {
    let (_dir, db) = db();
    let alice = user(&db, "alice", Role::User);
    let new = |visibility| {
        create(
            &db,
            SiteName::Chosen(&label("garden")),
            visibility,
            &alice,
            NOW,
        )
    };
    assert_eq!(new(Visibility::Internal), SiteCreation::UnknownZone);
    assert_eq!(
        db.may_host(&org(), &alice, Visibility::Internal).unwrap(),
        None
    );
    put(&db, "example.org", &Zone::default());
    assert_eq!(
        new(Visibility::Public),
        SiteCreation::Refused(HostingDenial::PublicNotAllowed)
    );
    assert_eq!(
        db.site(&org(), &label("garden"), Whose::Everybody).unwrap(),
        None
    );
    let SiteCreation::Created { site, grant } = new(Visibility::Internal) else {
        panic!("refused");
    };
    assert!(grant.permanent && !grant.public);
    let site = *site;
    assert_eq!(
        site,
        Site {
            id: site.id,
            zone: "example.org".to_owned(),
            name: "garden".to_owned(),
            address: "garden.example.org".to_owned(),
            chosen: true,
            owner_id: alice.user_id(),
            visibility: Visibility::Internal,
            created_at: NOW,
            updated_at: NOW,
            first_published_at: None,
            name_held_until: None,
            state: SiteState::Draft,
            expires_at: None,
            grace_from: None,
            usage: SiteUsage::default(),
            version: None,
            password: None,
            text: None,
            edit_link_at: None,
            hosting_lost: None,
            blocked_at: None,
        }
    );
    assert_eq!(
        db.site(&org(), &label("garden"), Whose::Everybody).unwrap(),
        Some(site.clone())
    );
    let log = db.audit_log().unwrap();
    let row = log.last().unwrap();
    assert_eq!(
        (row.action.as_str(), row.kind.as_str(), row.key.as_str()),
        ("created", SITE_KIND, site.id.to_string().as_str())
    );
    assert_eq!(row.actor.as_deref(), Some("user:1/session"));
}

#[test]
fn a_dry_run_creates_changes_and_deletes_nothing() {
    let (_dir, db) = db();
    let alice = user(&db, "alice", Role::User);
    put(
        &db,
        "example.org",
        &Zone {
            public_sites: true,
            ..Zone::default()
        },
    );
    let dry = WriteContext {
        dry_run: true,
        ..ctx(NOW)
    };
    let name = label("garden");
    let new = NewSite {
        zone: &org(),
        name: SiteName::Chosen(&name),
        visibility: Visibility::Internal,
        app_host: APP,
    };
    let _planned = created(db.create_site(&new, &alice, &dry).unwrap());
    assert_eq!(db.site(&org(), &name, Whose::Everybody).unwrap(), None);
    let site = created(db.create_site(&new, &alice, &ctx(NOW)).unwrap());
    let rows = db.audit_log().unwrap().len();
    let outcome = db
        .change_visibility(site.id, &owner(&alice), Visibility::Public, &dry)
        .unwrap();
    assert!(matches!(outcome, SiteStep::Done(Change::Updated, _)));
    assert_eq!(delete_site(&db, &org(), &name, &dry), Some(site.clone()));
    assert_eq!(
        db.site(&org(), &name, Whose::Everybody).unwrap(),
        Some(site)
    );
    assert_eq!(db.audit_log().unwrap().len(), rows);
}

/// ZT-11 of the threat model: one name per layer, and the free ones next to them.
#[test]
fn a_reserved_name_is_refused_in_every_layer() {
    let (_dir, db) = db();
    let alice = user(&db, "alice", Role::User);
    put(
        &db,
        "example.org",
        &Zone {
            reserved_names: vec!["vault".to_owned()],
            ..Zone::default()
        },
    );
    put(&db, "deep.web.example.org", &Zone::default());
    let _ = db
        .put(
            "settings",
            "reserved-names",
            r#"{"names":["intranet"]}"#,
            &Preconditions::default(),
            &ctx(NOW),
        )
        .unwrap();
    for (name, layer) in [
        ("intranet", ReservedBy::Instance),
        ("vault", ReservedBy::Zone),
        ("stuffing", ReservedBy::Derived),
        ("web", ReservedBy::Derived),
    ] {
        assert_eq!(
            choose(&db, name, &alice, NOW),
            SiteCreation::NameReserved(layer),
            "{name}"
        );
    }
    let _ = created(choose(&db, "deep", &alice, NOW));
}

#[test]
fn a_name_belongs_to_one_site_of_a_zone() {
    let (_dir, db) = db();
    let (alice, bob) = (user(&db, "alice", Role::User), user(&db, "bob", Role::User));
    put(&db, "example.org", &Zone::default());
    put(&db, "example.com", &Zone::default());
    let _ = created(choose(&db, "garden", &alice, NOW));
    for host in [&alice, &bob] {
        assert_eq!(choose(&db, "garden", host, NOW), SiteCreation::NameTaken);
    }
    let elsewhere = db
        .create_site(
            &NewSite {
                zone: &Domain::parse("example.com").unwrap(),
                name: SiteName::Chosen(&label("garden")),
                visibility: Visibility::Internal,
                app_host: APP,
            },
            &bob,
            &ctx(NOW),
        )
        .unwrap();
    assert_eq!(created(elsewhere).address, "garden.example.com");
    // The table refuses it as well.
    let again =
        "INSERT INTO sites (zone_id, name, chosen, owner_id, visibility, created_at, updated_at)
                 SELECT zone_id, name, chosen, owner_id, visibility, 1, 1 FROM sites LIMIT 1";
    assert!(db.lock().unwrap().execute(again, []).is_err());
}

#[test]
fn a_drawn_name_is_the_first_free_one() {
    let (_dir, db) = db();
    let (alice, bob) = (user(&db, "alice", Role::User), user(&db, "bob", Role::User));
    put(
        &db,
        "example.org",
        &Zone {
            anonymous_hosting: true,
            reserved_names: vec!["reservedaa".to_owned()],
            ..Zone::default()
        },
    );
    let random = |names: &[&str], host: &SiteHost<'_>| {
        let draws: Vec<_> = names.iter().map(|name| drawing(name)).collect();
        create(
            &db,
            SiteName::Random(&draws),
            Visibility::Internal,
            host,
            NOW,
        )
    };
    let _taken = created(choose(&db, "takenabcde", &alice, NOW));
    let _gone = created(choose(&db, "heyabcdefg", &alice, NOW));
    in_use(&db, "heyabcdefg");
    let _ = gone(&db, "heyabcdefg", NOW);
    let unusable = ["reservedaa", "takenabcde", "heyabcdefg"];
    for host in [&bob, &SiteHost::Anonymous] {
        assert_eq!(random(&unusable, host), SiteCreation::NoFreeDraw);
    }
    assert_eq!(random(&[], &bob), SiteCreation::NoFreeDraw);
    let site = created(random(
        &["reservedaa", "takenabcde", "freeabcdef", "neverneeds"],
        &SiteHost::Anonymous,
    ));
    assert_eq!(site.name, "freeabcdef");
    assert!(!site.chosen);
    assert_eq!(site.owner_id, None);
    assert_eq!(site.visibility, Visibility::Internal);
}

#[test]
fn an_anonymous_client_chooses_no_name() {
    let (_dir, db) = db();
    put(
        &db,
        "example.org",
        &Zone {
            anonymous_hosting: true,
            ..Zone::default()
        },
    );
    assert_eq!(
        choose(&db, "garden", &SiteHost::Anonymous, NOW),
        SiteCreation::ChoiceNeedsAccount
    );
}

/// ZT-10: the table itself refuses a site that is public without an owner, or anonymous with a chosen name.
#[test]
fn the_table_has_no_anonymous_public_site() {
    let (_dir, db) = db();
    put(&db, "example.org", &Zone::default());
    let insert = |visibility: &str, chosen: i64| {
        db.lock().unwrap().execute(
            "INSERT INTO sites (zone_id, name, chosen, owner_id, visibility, created_at, updated_at)
             VALUES (1, 'garden', ?2, NULL, ?1, 1, 1)",
            params![visibility, chosen],
        )
    };
    assert!(insert("public", 0).is_err());
    assert!(insert("internal", 1).is_err());
    assert!(insert("secret", 0).is_err());
    assert!(insert("internal", 0).is_ok());
}

#[test]
fn the_owner_changes_the_visibility_within_the_policy() {
    let (_dir, db) = db();
    let (alice, bob) = (
        user(&db, "alice", Role::User),
        user(&db, "bob", Role::Admin),
    );
    let public = Zone {
        public_sites: true,
        anonymous_hosting: true,
        ..Zone::default()
    };
    put(&db, "example.org", &public);
    let site = created(choose(&db, "garden", &alice, NOW));
    let switch = |id: i64, host: &SiteHost<'_>, visibility| {
        db.change_visibility(id, &owner(host), visibility, &ctx(NOW + 1))
            .unwrap()
    };
    // Not somebody else's, whatever the role, and none that does not exist.
    assert_eq!(
        switch(site.id, &bob, Visibility::Public),
        SiteStep::NotFound
    );
    assert_eq!(
        switch(site.id + 1, &alice, Visibility::Public),
        SiteStep::NotFound
    );
    let open = Site {
        visibility: Visibility::Public,
        updated_at: NOW + 1,
        ..site.clone()
    };
    assert_eq!(
        switch(site.id, &alice, Visibility::Public),
        SiteStep::Done(Change::Updated, Box::new(open.clone()))
    );
    assert_eq!(
        db.site(&org(), &label("garden"), Whose::Everybody).unwrap(),
        Some(open.clone())
    );
    let row = db.audit_log().unwrap().pop().unwrap();
    assert_eq!(
        (
            row.action.as_str(),
            row.kind.as_str(),
            row.category.as_str()
        ),
        ("updated", "site", "resource")
    );
    assert_eq!(row.key, site.id.to_string());
    assert_eq!(row.actor.as_deref(), Some("user:1/session"));
    assert_eq!(
        (row.before.as_deref(), row.after.as_deref()),
        (Some("internal"), Some("public"))
    );
    assert_eq!(
        switch(site.id, &alice, Visibility::Public),
        SiteStep::Done(Change::Unchanged, Box::new(open))
    );
    // Switched off: it can still be withdrawn, and not published again.
    put(
        &db,
        "example.org",
        &Zone {
            enabled: false,
            ..public
        },
    );
    assert_eq!(
        switch(site.id, &alice, Visibility::Internal),
        SiteStep::Done(
            Change::Updated,
            Box::new(Site {
                updated_at: NOW + 1,
                ..site
            })
        )
    );
    assert_eq!(
        switch(site.id, &alice, Visibility::Public),
        SiteStep::Denied(HostingDenial::ZoneDisabled)
    );
}

/// #54: nobody can prove yet that an anonymous site is theirs, so an anonymous caller cannot even be passed. An account
/// does not own it either.
#[test]
fn nobody_changes_an_anonymous_site() {
    let (_dir, db) = db();
    let alice = user(&db, "alice", Role::Admin);
    put(
        &db,
        "example.org",
        &Zone {
            public_sites: true,
            anonymous_hosting: true,
            ..Zone::default()
        },
    );
    let draws = [drawing("abcdefghij")];
    let host = &SiteHost::Anonymous;
    let internal = Visibility::Internal;
    let site = created(create(&db, SiteName::Random(&draws), internal, host, NOW));
    let alice = owner(&alice);
    let draft = "0".repeat(32);
    let day = Lifetime::Preset(Preset::Day);
    let now = ctx(NOW);
    for step in [
        db.change_visibility(site.id, &alice, Visibility::Public, &now),
        db.change_visibility(site.id, &alice, internal, &now),
        db.start_version(site.id, &draft, &alice, &now),
        db.begin_publish(site.id, &draft, Some(day), &alice, &now),
        db.put_site_up(site.id, &alice, &now),
        db.set_lifetime(site.id, day, &alice, &now),
        db.delete_site(site.id, Whose::Account(alice.user_id()), &now),
        db.take_site_down(site.id, Whose::Account(alice.user_id()), &now),
        db.drop_version(site.id, &draft, Whose::Account(alice.user_id()), &now),
    ] {
        assert_eq!(step.unwrap(), SiteStep::NotFound);
    }
    let mine = Whose::Account(alice.user_id());
    assert_eq!(db.site_by_id(site.id, mine).unwrap(), None);
    assert_eq!(db.site(&org(), &label("abcdefghij"), mine).unwrap(), None);
    assert_eq!(
        db.site_by_id(site.id, Whose::Everybody).unwrap(),
        Some(site)
    );
}

#[test]
fn an_account_that_is_gone_or_disabled_hosts_nothing() {
    let (_dir, db) = db();
    put(&db, "example.org", &Zone::default());
    let alice = user(&db, "alice", Role::User);
    let ask = |host: &SiteHost<'_>| db.may_host(&org(), host, Visibility::Internal);
    assert!(matches!(
        ask(&SiteHost::Session { user_id: 999 }),
        Err(DbError::UnknownUser(999))
    ));
    assert!(ask(&alice).unwrap().unwrap().is_ok());
    let _rows = db
        .lock()
        .unwrap()
        .execute("UPDATE users SET disabled_at = 5", [])
        .unwrap();
    assert!(matches!(ask(&alice), Err(DbError::AccountDisabled(_))));
}

/// HT-16: a deleted chosen name that was in use is free for its last owner and for nobody else, for exactly 90 days.
#[test]
fn a_deleted_name_waits_for_its_owner() {
    let (_dir, db) = db();
    let (alice, bob) = (
        user(&db, "alice", Role::User),
        user(&db, "bob", Role::Admin),
    );
    put(&db, "example.org", &Zone::default());
    let _ = created(choose(&db, "garden", &alice, NOW));
    in_use(&db, "garden");
    let first = db
        .site(&org(), &label("garden"), Whose::Everybody)
        .unwrap()
        .unwrap();
    assert_eq!(
        (first.first_published_at, first.name_held_until),
        (Some(NOW - DAY), None)
    );
    let delete = |now| gone(&db, "garden", now);
    assert_eq!(delete(NOW), Some(first.clone()));
    assert_eq!(delete(NOW), None);
    let end = NOW + NAME_HOLD_DAYS * DAY;
    assert_eq!(
        choose(&db, "garden", &bob, end - 1),
        SiteCreation::NameTaken
    );
    // Its owner takes it back; the next deletion starts a new hold.
    let second = created(choose(&db, "garden", &alice, NOW + DAY));
    assert!(second.id > first.id, "an id is not used again");
    assert_eq!(
        (second.first_published_at, second.name_held_until),
        (None, Some(end))
    );
    in_use(&db, "garden");
    let holds = || -> i64 {
        db.lock()
            .unwrap()
            .query_row("SELECT COUNT(*) FROM site_name_holds", [], |row| row.get(0))
            .unwrap()
    };
    assert_eq!(holds(), 0);
    let _ = delete(NOW + 2 * DAY);
    assert_eq!(choose(&db, "garden", &bob, end), SiteCreation::NameTaken);
    let end = end + 2 * DAY;
    assert_eq!(db.purge_ended_name_holds(end - 1).unwrap(), 0);
    assert_eq!(
        choose(&db, "garden", &bob, end - 1),
        SiteCreation::NameTaken
    );
    // Free at the end, whether or not the purge ran.
    let theirs = created(choose(&db, "garden", &bob, end));
    assert_eq!(theirs.owner_id, bob.user_id());
    assert_eq!(
        theirs.name_held_until, None,
        "the hold of somebody else is over"
    );
    in_use(&db, "garden");
    let _ = delete(end);
    assert_eq!(
        choose(&db, "garden", &alice, end + 1),
        SiteCreation::NameTaken,
        "the last owner is somebody else now"
    );
    assert_eq!(
        db.purge_ended_name_holds(end + NAME_HOLD_DAYS * DAY)
            .unwrap(),
        1
    );
}

/// ADR 0055: a name is held only when its site was published for a day, however it is deleted.
#[test]
fn a_name_that_was_hardly_used_is_free_at_once() {
    let (_dir, db) = db();
    let (alice, bob) = (user(&db, "alice", Role::User), user(&db, "bob", Role::User));
    put(&db, "example.org", &Zone::default());
    let delete = |now| {
        let _ = gone(&db, "garden", now);
    };
    // Never published, however old it is.
    let _ = created(choose(&db, "garden", &alice, NOW));
    delete(NOW + 400 * DAY);
    // Published for a moment less than a day.
    let _ = created(choose(&db, "garden", &bob, NOW));
    publish(&db, &org(), &label("garden"), NOW + 5);
    delete(NOW + 5 + DAY - 1);
    let _ = created(choose(&db, "garden", &alice, NOW));
    // For a day. A later publication and an offline time count for nothing.
    for at in [NOW + 5, NOW + 6, NOW + DAY] {
        publish(&db, &org(), &label("garden"), at);
    }
    let site = db
        .site(&org(), &label("garden"), Whose::Everybody)
        .unwrap()
        .unwrap();
    assert_eq!(site.first_published_at, Some(NOW + 5));
    assert_eq!(site.name_hold(NOW + 5 + DAY - 1), None);
    assert_eq!(
        site.name_hold(NOW + 5 + DAY),
        Some(NOW + 5 + DAY + HOLD),
        "the owner can be told before the deletion"
    );
    delete(NOW + 5 + DAY);
    assert_eq!(
        choose(&db, "garden", &bob, NOW + 4 + DAY + HOLD),
        SiteCreation::NameTaken
    );
    // Neither an unknown site nor one in another zone is touched.
    publish(&db, &org(), &label("shed"), NOW);
}

/// Only the site itself is published, not one of the same name in another zone.
#[test]
fn a_publication_belongs_to_one_site() {
    let (_dir, db) = db();
    let alice = user(&db, "alice", Role::User);
    let com = Domain::parse("example.com").unwrap();
    put(&db, "example.org", &Zone::default());
    put(&db, "example.com", &Zone::default());
    let _ = created(choose(&db, "garden", &alice, NOW));
    let _ = created(choose(&db, "shed", &alice, NOW));
    let other = NewSite {
        zone: &com,
        name: SiteName::Chosen(&label("garden")),
        visibility: Visibility::Internal,
        app_host: APP,
    };
    let _ = created(db.create_site(&other, &alice, &ctx(NOW)).unwrap());
    in_use(&db, "garden");
    let first = |zone: &Domain, name: &str| {
        let site = db
            .site(zone, &label(name), Whose::Everybody)
            .unwrap()
            .unwrap();
        (site.first_published_at, site.updated_at)
    };
    assert_eq!(first(&org(), "garden"), (Some(NOW - DAY), NOW - DAY));
    assert_eq!(first(&org(), "shed"), (None, NOW));
    assert_eq!(first(&com, "garden"), (None, NOW));
}

/// ADR 0055: whoever takes a name back that was in use, and deletes it again at once, does not free it for a
/// stranger. The hold goes on as if the name had not been taken back.
#[test]
fn a_name_that_is_taken_back_keeps_its_hold() {
    let (_dir, db) = db();
    let (alice, bob) = (user(&db, "alice", Role::User), user(&db, "bob", Role::User));
    put(&db, "example.org", &Zone::default());
    let delete = |now| {
        let _ = gone(&db, "garden", now);
    };
    let _ = created(choose(&db, "garden", &alice, NOW));
    in_use(&db, "garden");
    delete(NOW);
    let end = NOW + HOLD;
    for day in 1..4 {
        let _ = created(choose(&db, "garden", &alice, NOW + day * DAY));
        delete(NOW + day * DAY + 1);
    }
    assert_eq!(
        choose(&db, "garden", &bob, end - 1),
        SiteCreation::NameTaken
    );
    // When the old hold is over before the site goes, nothing is left of it.
    let site = created(choose(&db, "garden", &alice, end - 1));
    assert_eq!(site.name_hold(end - 1), Some(end));
    assert_eq!(site.name_hold(end), None);
    delete(end);
    let _ = created(choose(&db, "garden", &bob, end));
    // A hold that the site earned itself starts with the deletion.
    in_use(&db, "garden");
    delete(end);
    let _ = created(choose(&db, "garden", &bob, end + DAY));
    publish(&db, &org(), &label("garden"), end + DAY);
    delete(end + 2 * DAY);
    assert_eq!(
        choose(&db, "garden", &alice, end + 2 * DAY + HOLD - 1),
        SiteCreation::NameTaken
    );
}

/// #477: throw-away accounts cannot block names. What was in use stays held after the account.
#[test]
fn an_account_that_comes_and_goes_blocks_no_names() {
    let (_dir, db) = db();
    let bob = user(&db, "bob", Role::User);
    put(&db, "example.org", &Zone::default());
    let count = || -> i64 {
        db.lock()
            .unwrap()
            .query_row("SELECT COUNT(*) FROM site_name_holds", [], |row| row.get(0))
            .unwrap()
    };
    // How many sites went with the account, and how many names stay.
    let leave = || {
        let login = Login::parse("guest").unwrap();
        match db
            .delete_person(
                &login,
                None,
                &Preconditions::default(),
                crate::SiteFiles::Go,
                &ctx(NOW),
            )
            .inspect(|_deleted| files_gone(&db))
            .unwrap()
        {
            crate::PersonDeletion::Deleted(gone) => (gone.sites, gone.held_names),
            _ => panic!("the account stayed"),
        }
    };
    for round in 0..3 {
        let guest = user(&db, "guest", Role::User);
        for number in 0..100 {
            let name = format!("word{round}-{number}");
            let _ = created(choose(&db, &name, &guest, NOW));
            // Published, but only just.
            publish(&db, &org(), &label(&name), NOW - DAY + 1);
        }
        assert_eq!(leave(), (100, 0), "round {round}");
        assert_eq!(count(), 0, "round {round}");
    }
    let _ = created(choose(&db, "word0-0", &bob, NOW));
    let guest = user(&db, "guest", Role::User);
    let _ = created(choose(&db, "garden", &guest, NOW));
    in_use(&db, "garden");
    assert_eq!(leave(), (1, 1));
    assert_eq!(count(), 1);
    assert_eq!(choose(&db, "garden", &bob, NOW), SiteCreation::NameTaken);
}

/// #477: what is held below a site base that no zone has any more does not count, because nobody could release it.
/// The names stay held, and count again when a zone has the base again.
#[test]
fn names_below_a_former_site_base_do_not_count() {
    let (_dir, db) = db();
    let (alice, bob) = (user(&db, "alice", Role::User), user(&db, "bob", Role::User));
    let id = alice.user_id().unwrap();
    let moved = Zone {
        sub_level: Some("sites".to_owned()),
        ..Zone::default()
    };
    put(&db, "example.org", &Zone::default());
    store_raw(&db, "quotas", r#"{"sites_per_account":1}"#);
    let _ = created(choose(&db, "garden", &alice, NOW));
    in_use(&db, "garden");
    let _ = gone(&db, "garden", NOW);
    let used = || names_of(&db.lock().unwrap(), id, None, NOW).unwrap();
    let full = SiteCreation::TooManySites(1);
    assert_eq!(used(), 1);
    assert_eq!(choose(&db, "shed", &alice, NOW), full);
    // Another zone does not make it count.
    put(&db, "example.org", &moved);
    put(&db, "example.com", &Zone::default());
    assert_eq!(used(), 0);
    put(&db, "example.org", &Zone::default());
    assert_eq!(used(), 1);
    assert_eq!(choose(&db, "garden", &bob, NOW), SiteCreation::NameTaken);
    let _ = db
        .delete_zone(&org(), &Preconditions::default(), &ctx(NOW))
        .unwrap();
    assert_eq!(used(), 0);
    put(&db, "example.org", &moved);
    let _ = created(choose(&db, "shed", &alice, NOW));
}

#[test]
fn a_drawn_name_is_not_held() {
    let (_dir, db) = db();
    let (alice, bob) = (user(&db, "alice", Role::User), user(&db, "bob", Role::User));
    put(&db, "example.org", &Zone::default());
    let draws = [drawing("abcdefghij")];
    let _ = created(create(
        &db,
        SiteName::Random(&draws),
        Visibility::Internal,
        &alice,
        NOW,
    ));
    in_use(&db, "abcdefghij");
    let _ = gone(&db, "abcdefghij", NOW);
    let _ = created(choose(&db, "abcdefghij", &bob, NOW));
}

/// A zone that is deleted and made again does not free the names of its last owners.
#[test]
fn a_hold_outlives_its_zone() {
    let (_dir, db) = db();
    let (alice, bob) = (user(&db, "alice", Role::User), user(&db, "bob", Role::User));
    put(&db, "example.org", &Zone::default());
    let _ = created(choose(&db, "garden", &alice, NOW));
    in_use(&db, "garden");
    let _ = gone(&db, "garden", NOW);
    let _ = db
        .delete_zone(&org(), &Preconditions::default(), &ctx(NOW))
        .unwrap();
    put(&db, "example.org", &Zone::default());
    assert_eq!(choose(&db, "garden", &bob, NOW), SiteCreation::NameTaken);
    let _ = created(choose(&db, "garden", &alice, NOW));
}

/// The service account `deploy`, and the scope its tokens need to host.
fn deploy(db: &Database) -> (Login, i64, Scopes) {
    let login = Login::parse("deploy").unwrap();
    let _ = db
        .put_service_account(&login, Role::User, &Preconditions::default(), &ctx(NOW))
        .unwrap();
    let id = db.service_account(&login).unwrap().unwrap().id;
    (login, id, Scopes::parse(["sites:write"]).unwrap())
}

/// #527: the sites are deleted, their files are not, and nobody would do it. The list of sites comes first.
#[test]
fn a_service_account_stays_while_nobody_deletes_the_files_of_its_sites() {
    let (_dir, db) = db();
    put(&db, "example.org", &Zone::default());
    let (login, id, scopes) = deploy(&db);
    let host = SiteHost::Token {
        user_id: id,
        scopes: &scopes,
    };
    let site = created(choose(&db, "garden", &host, NOW));
    let delete = |files, dry_run| {
        let context = WriteContext {
            dry_run,
            ..ctx(NOW)
        };
        db.delete_service_account(&login, &Preconditions::default(), files, &context)
            .unwrap()
    };
    let _rows = db
        .lock()
        .unwrap()
        .execute(
            "UPDATE sites SET state = 'published' WHERE id = ?1",
            [site.id],
        )
        .unwrap();
    assert!(matches!(
        delete(crate::SiteFiles::Stay, false),
        ServiceDelete::Stranded(_)
    ));
    let _ = db
        .delete_site(site.id, Whose::Everybody, &ctx(NOW))
        .unwrap();
    let rows = db.audit_log().unwrap().len();
    for dry_run in [true, false] {
        assert_eq!(
            delete(crate::SiteFiles::Stay, dry_run),
            ServiceDelete::FilesRemain
        );
    }
    assert!(db.service_account(&login).unwrap().is_some());
    assert_eq!(db.audit_log().unwrap().len(), rows);
    assert!(matches!(
        delete(crate::SiteFiles::Go, true),
        ServiceDelete::Deleted(_)
    ));
    files_gone(&db);
    assert!(matches!(
        delete(crate::SiteFiles::Stay, false),
        ServiceDelete::Deleted(_)
    ));
}

/// SF50: a service account is not deleted while it has sites; nothing of it changes, and the answer
/// lists them.
#[test]
fn a_service_account_with_sites_stays() {
    let (_dir, db) = db();
    let bob = user(&db, "bob", Role::User);
    put(&db, "example.org", &Zone::default());
    let (login, id, scopes) = deploy(&db);
    let host = SiteHost::Token {
        user_id: id,
        scopes: &scopes,
    };
    let _ = created(choose(&db, "garden", &host, NOW));
    let _ = created(choose(&db, "attic", &host, NOW));
    let kept = created(choose(&db, "shed", &bob, NOW));
    let rows = db.audit_log().unwrap().len();
    let delete = |dry_run| {
        db.delete_service_account(
            &login,
            &Preconditions::default(),
            crate::SiteFiles::Go,
            &WriteContext {
                dry_run,
                ..ctx(NOW)
            },
        )
        .unwrap()
    };
    for dry_run in [true, false] {
        let ServiceDelete::Stranded(found) = delete(dry_run) else {
            panic!("the account went with its sites");
        };
        assert_eq!(found.total, 2);
        let listed: Vec<_> = found
            .sites
            .iter()
            .map(|entry| (entry.site.address.as_str(), entry.reason))
            .collect();
        assert_eq!(
            listed,
            [
                ("attic.example.org", Stranding::AccountDeleted),
                ("garden.example.org", Stranding::AccountDeleted)
            ]
        );
    }
    assert!(db.service_account(&login).unwrap().is_some());
    assert_eq!(db.audit_log().unwrap().len(), rows);
    // One site is enough.
    let _ = gone(&db, "attic", NOW);
    assert!(matches!(delete(false), ServiceDelete::Stranded(found) if found.total == 1));

    in_use(&db, "garden");
    // Without sites it goes. The names are held for nobody then, also not for a new account with the login.
    let _ = gone(&db, "garden", NOW);
    assert!(matches!(delete(true), ServiceDelete::Deleted(_)));
    assert!(matches!(delete(false), ServiceDelete::Deleted(_)));
    assert_eq!(db.service_account(&login).unwrap(), None);
    assert_eq!(
        db.site(&org(), &label("shed"), Whose::Everybody).unwrap(),
        Some(kept)
    );
    let (_, again, _) = deploy(&db);
    let again = SiteHost::Token {
        user_id: again,
        scopes: &scopes,
    };
    for host in [&bob, &again] {
        assert_eq!(choose(&db, "garden", host, NOW), SiteCreation::NameTaken);
    }
}

/// A site made while its account is deleted: one of the two is refused, whoever is first.
#[test]
fn a_site_and_the_deletion_of_its_account_do_not_pass_each_other() {
    let dir = tempfile::tempdir().unwrap();
    // Handles of their own, as two processes have them.
    let open = || Database::open(&dir.path().join("race.sqlite3")).unwrap();
    let (db, first, second) = (open(), open(), open());
    let _ = db.migrate().unwrap();
    put(&db, "example.org", &Zone::default());
    for round in 0..20 {
        let (login, id, scopes) = deploy(&db);
        let name = label(&format!("site{round:03}"));
        let start = std::sync::Barrier::new(2);
        let (made, deleted) = std::thread::scope(|scope| {
            let made = scope.spawn(|| {
                let _ = start.wait();
                first.create_site(
                    &NewSite {
                        zone: &org(),
                        name: SiteName::Chosen(&name),
                        visibility: Visibility::Internal,
                        app_host: "app.example.net",
                    },
                    &SiteHost::Token {
                        user_id: id,
                        scopes: &scopes,
                    },
                    &ctx(NOW),
                )
            });
            let deleted = scope.spawn(|| {
                let _ = start.wait();
                second.delete_service_account(
                    &login,
                    &Preconditions::default(),
                    crate::SiteFiles::Go,
                    &ctx(NOW),
                )
            });
            (made.join().unwrap(), deleted.join().unwrap().unwrap())
        });
        let there = db.site(&org(), &name, Whose::Everybody).unwrap().is_some();
        let account = db.service_account(&login).unwrap().is_some();
        assert_eq!(there, account, "round {round}");
        if there {
            assert!(matches!(made, Ok(SiteCreation::Created { .. })));
            assert!(matches!(deleted, ServiceDelete::Stranded(found) if found.total == 1));
            let _site = delete_site(&db, &org(), &name, &ctx(NOW));
        } else {
            assert!(matches!(made, Err(DbError::UnknownUser(user)) if user == id));
            assert!(matches!(deleted, ServiceDelete::Deleted(_)));
        }
    }
}

/// A person is deleted with the sites: the site goes, its chosen name is held for nobody until the end of the hold.
#[test]
fn the_sites_of_a_deleted_person_go() {
    let (_dir, db) = db();
    let (alice, bob) = (user(&db, "alice", Role::User), user(&db, "bob", Role::User));
    put(&db, "example.org", &Zone::default());
    let _ = created(choose(&db, "garden", &alice, NOW));
    in_use(&db, "garden");
    let outcome = db
        .delete_person(
            &Login::parse("alice").unwrap(),
            None,
            &Preconditions::default(),
            crate::SiteFiles::Go,
            &ctx(NOW),
        )
        .unwrap();
    assert!(matches!(outcome, crate::PersonDeletion::Deleted(gone) if gone.sites == 1));
    files_gone(&db);
    assert_eq!(
        db.site(&org(), &label("garden"), Whose::Everybody).unwrap(),
        None
    );
    let owner: Option<i64> = db
        .lock()
        .unwrap()
        .query_row("SELECT owner_id FROM site_name_holds", [], |row| row.get(0))
        .unwrap();
    assert_eq!(owner, None);
    let end = NOW + NAME_HOLD_DAYS * DAY;
    assert_eq!(
        choose(&db, "garden", &bob, end - 1),
        SiteCreation::NameTaken
    );
    let _ = created(choose(&db, "garden", &bob, end));
}

/// #457: whoever took the old name of the app would get its bookmarks, saved passwords and browser storage.
#[test]
fn a_former_address_of_the_app_is_held() {
    let (_dir, db) = db();
    let boss = user(&db, "boss", Role::Admin);
    put(&db, "example.org", &Zone::default());
    db.hold_app_address("app.old.example.org", NOW).unwrap();
    db.hold_app_address(APP, NOW + DAY).unwrap();
    let end = NOW + DAY + HOLD;
    for now in [NOW + DAY, end - 1] {
        assert_eq!(
            choose(&db, "old", &boss, now),
            SiteCreation::NameReserved(ReservedBy::Derived)
        );
    }
    let _ = created(choose(&db, "old", &boss, end));
}

/// Stores a settings group as a former or a later version of the app, or another program, may have left it.
fn store_raw(db: &Database, group: &str, body: &str) {
    let _ = db
        .put(
            "settings",
            group,
            body,
            &Preconditions::default(),
            &ctx(NOW),
        )
        .unwrap();
}

/// #457: a name that a later release builds in, or any other stricter rule, frees none of the others.
#[test]
fn a_list_that_breaks_a_rule_still_reserves_its_names() {
    let (_dir, db) = db();
    let alice = user(&db, "alice", Role::User);
    put(&db, "example.org", &Zone::default());
    for list in [
        r#"{"names":["intranet","www"]}"#,
        r#"{"names":["intranet","intranet"]}"#,
        r#"{"names":["NOT A NAME","intranet"]}"#,
    ] {
        store_raw(&db, "reserved-names", list);
        assert_eq!(
            choose(&db, "intranet", &alice, NOW),
            SiteCreation::NameReserved(ReservedBy::Instance),
            "{list}"
        );
        assert_eq!(db.broken_site_settings().unwrap(), Vec::<&str>::new());
    }
}

/// #457: settings that cannot be read are an error and never the defaults, and writing them again helps.
#[test]
fn settings_that_cannot_be_read_stop_new_sites() {
    let (_dir, db) = db();
    let alice = user(&db, "alice", Role::User);
    put(&db, "example.org", &Zone::default());
    let wrong = || db.broken_site_settings().unwrap();
    assert_eq!(wrong(), Vec::<&str>::new());
    for (group, broken, good, message) in [
        (
            "reserved-names",
            r#"{"names":["intranet"],"more":1}"#,
            r#"{"names":["intranet"]}"#,
            "the settings group reserved-names cannot be read",
        ),
        (
            "quotas",
            "{}",
            r#"{"sites_per_account":5}"#,
            "the settings group quotas cannot be read",
        ),
    ] {
        store_raw(&db, group, broken);
        let refused = db.create_site(
            &NewSite {
                zone: &org(),
                name: SiteName::Chosen(&label("garden")),
                visibility: Visibility::Internal,
                app_host: APP,
            },
            &alice,
            &ctx(NOW),
        );
        assert!(matches!(refused, Err(DbError::Corrupt(text)) if text == message));
        assert_eq!(wrong(), [message]);
        store_raw(&db, group, good);
        assert_eq!(wrong(), Vec::<&str>::new());
    }
    // #477: two broken groups are two sentences.
    for group in ["quotas", "reserved-names"] {
        store_raw(&db, group, "[]");
    }
    assert_eq!(
        wrong(),
        [
            "the settings group reserved-names cannot be read",
            "the settings group quotas cannot be read"
        ]
    );
    // One about texts or archives stops no site.
    store_raw(&db, "quotas", r#"{"sites_per_account":5}"#);
    store_raw(&db, "reserved-names", r#"{"names":[]}"#);
    store_raw(&db, "texts", "{}");
    assert_eq!(wrong(), ["the settings group texts cannot be read"]);
    store_raw(&db, "texts", &canonical(&TextSettings::default()));
    assert_eq!(db.archive_settings().unwrap(), ArchiveSettings::default());
    let other = r#"{"ratio":50,"at_once":4,"at_once_per_account":2}"#;
    store_raw(&db, "archives", other);
    assert_eq!(wrong(), Vec::<&str>::new());
    assert_eq!(canonical(&db.archive_settings().unwrap()), other);
    store_raw(&db, "archives", r#"{"ratio":50}"#);
    let message = "the settings group archives cannot be read";
    assert_eq!(wrong(), [message]);
    assert!(matches!(db.archive_settings(), Err(DbError::Corrupt(text)) if text == message));
    store_raw(&db, "archives", other);
    store_raw(&db, "anonymous-sites", r#"{"sites":5}"#);
    let message = "the settings group anonymous-sites cannot be read";
    assert_eq!(wrong(), [message]);
    let conn = db.lock().unwrap();
    conn.execute_batch("ALTER TABLE resources RENAME TO elsewhere")
        .unwrap();
    drop(conn);
    assert!(matches!(db.broken_site_settings(), Err(DbError::Sqlite(_))));
    let conn = db.lock().unwrap();
    conn.execute_batch(
        "ALTER TABLE elsewhere RENAME TO resources; DELETE FROM resources WHERE kind = 'settings'",
    )
    .unwrap();
    drop(conn);
    let _ = created(choose(&db, "garden", &alice, NOW));
}

/// #457: sites and held names count together, so making and deleting sites in turn blocks no more names than
/// the account may have.
#[test]
fn an_account_has_a_limited_number_of_names() {
    let (_dir, db) = db();
    let (alice, boss) = (
        user(&db, "alice", Role::User),
        user(&db, "boss", Role::Admin),
    );
    put(&db, "example.org", &Zone::default());
    put(&db, "example.com", &Zone::default());
    store_raw(&db, "quotas", r#"{"sites_per_account":3}"#);
    let delete = |name: &str, now| {
        in_use(&db, name);
        let _ = gone(&db, name, now);
    };
    let full = SiteCreation::TooManySites(3);
    let _ = created(choose(&db, "first", &alice, NOW));
    let _ = created(choose(&db, "second", &alice, NOW));
    delete("first", NOW);
    delete("second", NOW + DAY);
    let _ = created(choose(&db, "third", &alice, NOW + DAY));
    // One site and two held names; also elsewhere and for a drawn name.
    assert_eq!(choose(&db, "fourth", &alice, NOW + DAY), full);
    let draws = [drawing("abcdefghij")];
    let random = SiteName::Random(&draws);
    assert_eq!(
        create(&db, random, Visibility::Internal, &alice, NOW + DAY),
        full
    );
    let elsewhere = db.create_site(
        &NewSite {
            zone: &Domain::parse("example.com").unwrap(),
            name: SiteName::Chosen(&label("first")),
            visibility: Visibility::Internal,
            app_host: APP,
        },
        &alice,
        &ctx(NOW + DAY),
    );
    assert_eq!(elsewhere.unwrap(), full);
    // A name of its own that is held takes no new place.
    let _ = created(choose(&db, "first", &alice, NOW + DAY));
    // Somebody else is not concerned, and is told the same about a taken name as ever.
    let _ = created(choose(&db, "fourth", &boss, NOW + DAY));
    assert_eq!(
        choose(&db, "fourth", &alice, NOW + DAY),
        SiteCreation::NameTaken
    );
    // The end of a hold frees its place, at the same moment as the name.
    let end = NOW + DAY + HOLD;
    assert_eq!(choose(&db, "fifth", &alice, end - 1), full);
    let _ = created(choose(&db, "fifth", &alice, end));
}

#[test]
fn the_limit_is_a_hundred_names_unless_the_admin_says_something_else() {
    let (_dir, db) = db();
    let alice = user(&db, "alice", Role::User);
    put(&db, "example.org", &Zone::default());
    for number in 0..100 {
        let name = format!("word{number}");
        let _ = created(choose(&db, &name, &alice, NOW));
        in_use(&db, &name);
        let _ = gone(&db, &name, NOW);
    }
    assert_eq!(
        choose(&db, "word100", &alice, NOW),
        SiteCreation::TooManySites(100)
    );
    store_raw(&db, "quotas", r#"{"sites_per_account":101}"#);
    let _ = created(choose(&db, "word100", &alice, NOW));
}

#[test]
fn a_new_app_address_finds_the_sites_in_its_way() {
    let (_dir, db) = db();
    let alice = user(&db, "alice", Role::User);
    put(&db, "example.org", &Zone::default());
    let _ = created(choose(&db, "garden", &alice, NOW));
    for free in [
        "example.org",
        APP,
        "garden.example.com",
        "xgarden.example.org",
    ] {
        assert_eq!(db.sites_at_app_address(free).unwrap(), None, "{free}");
    }
    for taken in ["garden.example.org", "app.garden.example.org"] {
        let found = db.sites_at_app_address(taken).unwrap().unwrap();
        assert_eq!(found.total, 1);
        assert_eq!(found.sites[0].reason, Stranding::AppAddress);
        assert_eq!(found.sites[0].site.address, "garden.example.org");
    }
}

#[test]
fn an_impossible_visibility_is_an_error() {
    let (_dir, db) = db();
    let alice = user(&db, "alice", Role::User);
    put(&db, "example.org", &Zone::default());
    let _ = created(choose(&db, "garden", &alice, NOW));
    let conn = db.lock().unwrap();
    conn.execute_batch("PRAGMA ignore_check_constraints = ON; UPDATE sites SET visibility = 'x';")
        .unwrap();
    drop(conn);
    assert!(matches!(
        db.site(&org(), &label("garden"), Whose::Everybody),
        Err(DbError::Corrupt("a site has an unknown visibility"))
    ));
}

/// What a random step does.
#[derive(Debug, Clone)]
enum Step {
    Create(usize, usize),
    Publish(usize),
    Delete(usize),
    Wait(i64),
}

fn step() -> impl Strategy<Value = Step> {
    prop_oneof![
        3 => (0..3_usize, 0..2_usize).prop_map(|(name, owner)| Step::Create(name, owner)),
        2 => (0..3_usize).prop_map(Step::Publish),
        2 => (0..3_usize).prop_map(Step::Delete),
        1 => (0..=60_i64).prop_map(Step::Wait),
    ]
}

crate::tests::database_proptest! {
    #![cases(24)]

    /// In every order of creating, publishing, deleting and waiting, a name has one site at most, and once it was in
    /// use for a day it changes hands only after 90 days without a site that was.
    #[test]
    fn a_name_changes_hands_only_after_the_hold(steps in prop::collection::vec(step(), 1..24)) {
        const NAMES: [&str; 3] = ["garden", "shed", "notes"];
        let (_dir, db) = db();
        let hosts = [user(&db, "alice", Role::User), user(&db, "bob", Role::User)];
        put(&db, "example.org", &Zone::default());
        let mut now = NOW;
        // For each name: who has it and since when it is published, and who had it in use until when.
        let mut owners: [Option<(usize, Option<i64>)>; 3] = [None; 3];
        let mut last: [Option<(usize, i64)>; 3] = [None; 3];
        for step in steps {
            match step {
                Step::Wait(days) => now = now.saturating_add(days.saturating_mul(DAY)),
                Step::Publish(name) => {
                    publish(&db, &org(), &label(NAMES[name]), now);
                    if let Some((_owner, published)) = &mut owners[name] {
                        let _first = published.get_or_insert(now);
                    }
                }
                Step::Delete(name) => {
                    let deleted = gone(&db, NAMES[name], now);
                    prop_assert_eq!(deleted.is_some(), owners[name].is_some());
                    if let Some((owner, Some(first))) = owners[name].take()
                        && now.saturating_sub(first) >= DAY
                    {
                        last[name] = Some((owner, now));
                    }
                }
                Step::Create(name, owner) => {
                    let outcome = choose(&db, NAMES[name], &hosts[owner], now);
                    let held = last[name]
                        .is_some_and(|(before, at)| before != owner && now.saturating_sub(at) < HOLD);
                    if owners[name].is_some() || held {
                        prop_assert_eq!(outcome, SiteCreation::NameTaken);
                    } else {
                        let _ = created(outcome);
                        owners[name] = Some((owner, None));
                        // Whoever takes the own name back keeps the hold, another one starts without.
                        last[name] = last[name].filter(|(before, _at)| *before == owner);
                    }
                }
            }
        }
    }
}
