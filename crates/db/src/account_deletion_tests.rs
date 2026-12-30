//! Tests of [`crate::account_deletion`].

use std::path::Path;

use proptest::prelude::*;
use rusqlite::types::Value;
use stuffcloud_core::admin_account::{AccountState, AdminAccountSpec};
use stuffcloud_core::scope::Scopes;
use stuffcloud_core::session::Timeouts;
use stuffcloud_core::token::Token;

use super::*;
use crate::account_data::tests::{NOW, ctx, db, everything, fill, hashes, rows_of, texts};
use crate::{
    Credential, CredentialKind, IssuedSecret, NewSession, PersonWrite, TABLES, TokenFields, User,
    token_hash,
};

const WANDA: &str = "personal-wanda";
const ROOT: &str = "rootadmin";

const NOBODY: Preconditions = Preconditions {
    if_match: None,
    if_none_match: None,
};

fn login(name: &str) -> Login {
    Login::parse(name).unwrap()
}

fn delete(db: &Database, name: &str, dry_run: bool) -> PersonDeletion {
    db.delete_person(&login(name), None, &NOBODY, SiteFiles::Go, &ctx(dry_run))
        .unwrap()
}

/// What went, of a deletion that has to go ahead.
fn gone(outcome: PersonDeletion) -> DeletedPerson {
    match outcome {
        PersonDeletion::Deleted(deleted) => *deleted,
        _ => panic!("the account was not deleted"),
    }
}

/// Where the database still has one of the texts or hashes.
fn found_in_rows(db: &Database, texts: &[String], hashes: &[Vec<u8>]) -> Vec<String> {
    everything(db)
        .into_iter()
        .filter(|(_place, value)| match value {
            Value::Text(text) => texts.iter().any(|needle| text.contains(needle.as_str())),
            Value::Blob(bytes) => hashes.iter().any(|needle| holds(bytes, needle)),
            Value::Null | Value::Integer(_) | Value::Real(_) => false,
        })
        .map(|(place, _value)| place)
        .collect()
}

fn holds(bytes: &[u8], needle: &[u8]) -> bool {
    bytes.windows(needle.len()).any(|window| window == needle)
}

/// Which files of the database still have one of the texts or hashes.
fn found_in_files(dir: &Path, texts: &[String], hashes: &[Vec<u8>]) -> Vec<String> {
    let mut files: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|file| file.unwrap())
        .filter(|file| {
            let bytes = std::fs::read(file.path()).unwrap();
            texts
                .iter()
                .map(String::as_bytes)
                .chain(hashes.iter().map(Vec::as_slice))
                .any(|needle| holds(&bytes, needle))
        })
        .map(|file| file.file_name().into_string().unwrap())
        .collect();
    files.sort();
    files
}

/// The acceptance of #41: nothing of the person is left, in any column of any table, and after the clean-up
/// in no byte of the files either. The table of what is stored ([`TABLES`]) says where to look, and a new
/// table without a row in the fixture fails here.
#[test]
fn nothing_personal_is_left_of_a_deleted_account() {
    let (dir, db) = db();
    let root = fill(&db, ROOT, Role::Admin, 100);
    let wanda = fill(&db, WANDA, Role::User, 1);
    // More rows, so that pages were split and rewritten before the deletion.
    for number in 0..200_u8 {
        let _user = db
            .create_user(
                &format!("{WANDA}-{number}"),
                UserKind::Person,
                Role::User,
                None,
                NOW,
            )
            .unwrap();
    }
    for table in TABLES {
        assert_ne!(
            rows_of(&db, table, wanda.id),
            Some(0),
            "the fixture has no row in {}",
            table.name
        );
    }
    let before: Vec<Option<i64>> = TABLES
        .iter()
        .map(|table| rows_of(&db, table, root.id))
        .collect();
    let (texts, hashes) = (texts(WANDA), hashes(1));
    assert!(found_in_rows(&db, &texts, &hashes).len() > 15);

    for number in 0..200_u8 {
        let _gone = gone(delete(&db, &format!("{WANDA}-{number}"), false));
    }
    let _gone = gone(delete(&db, WANDA, false));

    for table in TABLES {
        assert!(
            matches!(rows_of(&db, table, wanda.id), None | Some(0)),
            "{}",
            table.name
        );
    }
    // The name of a site stays until its files are gone, without the account, and longer when the site was blocked or reported.
    assert_eq!(
        found_in_rows(&db, &texts, &hashes),
        ["site_name_holds.name", "site_removals.name"]
    );
    for removal in db.site_removals(0, 9).unwrap() {
        if removal
            .site
            .is_some_and(|(_base, name)| name.contains(WANDA))
        {
            assert!(db.removal_done(removal.id).unwrap());
        }
    }
    assert_eq!(
        found_in_rows(&db, &texts, &hashes),
        ["site_name_holds.name"]
    );
    let ended = db.lock().unwrap().execute(
        "DELETE FROM site_name_holds WHERE owner_id IS NULL AND name LIKE ?1 || '%'",
        [WANDA],
    );
    assert_eq!(ended.unwrap(), 1);
    assert_eq!(found_in_rows(&db, &texts, &hashes), Vec::<String>::new());
    // The log still has the old pages: this is what the clean-up is for.
    assert_ne!(
        found_in_files(dir.path(), &texts, &hashes),
        Vec::<String>::new()
    );
    assert_eq!(db.remove_traces(NOW).unwrap(), Traces::Gone);
    assert_eq!(
        found_in_files(dir.path(), &texts, &hashes),
        Vec::<String>::new()
    );
    // Nobody else lost anything.
    let after: Vec<Option<i64>> = TABLES
        .iter()
        .map(|table| rows_of(&db, table, root.id))
        .collect();
    assert_eq!(before, after);
}

#[test]
fn a_deletion_says_what_went() {
    let (_dir, db) = db();
    let _root = fill(&db, ROOT, Role::Admin, 100);
    let wanda = fill(&db, WANDA, Role::User, 1);
    let account = db.person(&login(WANDA)).unwrap().unwrap();
    let tokens = db.tokens_of(wanda.id, NOW).unwrap();
    let linked = identities(&db.lock().unwrap(), wanda.id).unwrap();
    assert_eq!(linked.len(), 1);
    let skip = db.audit_log().unwrap().len();
    let expected = DeletedPerson {
        account,
        ended: Ended {
            sessions: 1,
            tokens: 1,
            invitations: 1,
            reset_links: 1,
        },
        invitations_for_address: 1,
        revoked: tokens,
        passkeys: 1,
        authenticator_app: true,
        recovery_codes: 1,
        identities: linked,
        sign_in_changes: 1,
        sites: 1,
        // The one from before, and that of the blocked site.
        held_names: 2,
        service_accounts_to_check: Vec::new(),
        service_token_untold: false,
    };
    assert!(!expected.leaves_service_accounts());
    // A dry run says the same and changes nothing.
    assert_eq!(gone(delete(&db, WANDA, true)), expected);
    assert_eq!(db.audit_log().unwrap().len(), skip);
    assert!(db.person(&login(WANDA)).unwrap().is_some());
    assert_eq!(counts(&db), [0, 0, 0, 0]);
    assert_eq!(gone(delete(&db, WANDA, false)), expected);
    assert_eq!(counts(&db), [1, 0, 0, 0]);

    let rows: Vec<String> = db
        .audit_log()
        .unwrap()
        .into_iter()
        .skip(skip)
        .map(|row| format!("{} {}", row.action, row.kind))
        .collect();
    assert_eq!(
        rows,
        [
            "session.ended_by_deletion user",
            "token.revoked token",
            "invitation.revoked invitation",
            "invitation.revoked invitation",
            "deleted site",
            "user.deleted user",
        ]
    );
    let last = db.audit_log().unwrap().pop().unwrap();
    assert_eq!(last.key, wanda.id.to_string());
    assert_eq!(delete(&db, WANDA, false), PersonDeletion::NotFound);
}

#[test]
fn an_account_without_anything_goes_too() {
    let (_dir, db) = db();
    let bare = db
        .create_user("bare", UserKind::Person, Role::User, None, NOW)
        .unwrap();
    let deleted = gone(delete(&db, "bare", false));
    assert_eq!(deleted.account.user, bare);
    assert_eq!(deleted.ended, Ended::default());
    assert!(!deleted.authenticator_app);
    assert_eq!(deleted.passkeys + deleted.recovery_codes, 0);
}

#[test]
fn a_deletion_is_refused_for_nobody_a_service_account_and_an_old_tag() {
    let (_dir, db) = db();
    let _root = fill(&db, ROOT, Role::Admin, 100);
    let robot = db
        .create_user("robot", UserKind::Service, Role::User, None, NOW)
        .unwrap();
    assert_eq!(delete(&db, "nobody", false), PersonDeletion::NotFound);
    assert_eq!(delete(&db, "robot", false), PersonDeletion::ServiceAccount);
    assert_eq!(
        db.delete_own_account(robot.id, &NOBODY, SiteFiles::Go, &ctx(false))
            .unwrap(),
        PersonDeletion::ServiceAccount
    );
    assert!(matches!(
        db.delete_own_account(99, &NOBODY, SiteFiles::Go, &ctx(false)),
        Err(DbError::UnknownUser(99))
    ));
    let _wanda = fill(&db, WANDA, Role::User, 1);
    let tagged = |tag: &str| Preconditions {
        if_match: Some(stuffcloud_core::etag::Condition::parse(&format!("\"{tag}\"")).unwrap()),
        if_none_match: None,
    };
    let old = db.person(&login(WANDA)).unwrap().unwrap().etag();
    assert_eq!(
        db.delete_person(
            &login(WANDA),
            None,
            &tagged("other"),
            SiteFiles::Go,
            &ctx(false)
        )
        .unwrap(),
        PersonDeletion::PreconditionFailed
    );
    let _gone = gone(
        db.delete_person(
            &login(WANDA),
            None,
            &tagged(&old),
            SiteFiles::Go,
            &ctx(false),
        )
        .unwrap(),
    );
    // Somebody else takes the name: the tag of the old account allows nothing with the new one.
    let _newcomer = db
        .create_user(WANDA, UserKind::Person, Role::User, None, NOW)
        .unwrap();
    assert_eq!(
        db.delete_person(
            &login(WANDA),
            None,
            &tagged(&old),
            SiteFiles::Go,
            &ctx(false)
        )
        .unwrap(),
        PersonDeletion::PreconditionFailed
    );
    let admin = AdminAccountSpec {
        role: Role::Admin,
        state: AccountState::Active,
    };
    assert_eq!(
        db.put_person(&login(WANDA), admin, None, &tagged(&old), &ctx(false))
            .unwrap(),
        PersonWrite::PreconditionFailed
    );
}

/// #453: the owner names the account by its tag, because the session of the browser can be another one by now.
#[test]
fn an_owner_deletes_only_the_account_of_the_tag() {
    let (_dir, db) = db();
    let _root = fill(&db, ROOT, Role::Admin, 100);
    let wanda = fill(&db, WANDA, Role::User, 1);
    let other = fill(&db, "other", Role::User, 50);
    let tag_of = |name: &str| db.person(&login(name)).unwrap().unwrap().etag();
    let own = |id: i64, tag: &str, dry_run: bool| {
        let tagged = Preconditions {
            if_match: Some(stuffcloud_core::etag::Condition::parse(&format!("\"{tag}\"")).unwrap()),
            if_none_match: None,
        };
        db.delete_own_account(id, &tagged, SiteFiles::Go, &ctx(dry_run))
            .unwrap()
    };
    let (first, second) = (tag_of(WANDA), tag_of("other"));
    let rows = db.audit_log().unwrap().len();
    for dry_run in [true, false] {
        assert_eq!(
            own(other.id, &first, dry_run),
            PersonDeletion::PreconditionFailed
        );
        assert_eq!(
            own(wanda.id, &second, dry_run),
            PersonDeletion::PreconditionFailed
        );
    }
    assert_eq!(db.audit_log().unwrap().len(), rows);
    assert_eq!(db.user(other.id).unwrap(), Some(other.clone()));
    assert_eq!(gone(own(wanda.id, &first, false)).account.user, wanda);

    // Somebody makes the account again, with the same name and everything else the same.
    let again = db
        .create_user(WANDA, UserKind::Person, Role::User, None, NOW)
        .unwrap();
    assert_ne!(tag_of(WANDA), first);
    assert_eq!(
        own(again.id, &first, false),
        PersonDeletion::PreconditionFailed
    );
    assert_eq!(db.user(again.id).unwrap(), Some(again));
}

/// #453: a chosen name that was in use is held after its site and after the account, so the answer counts it with and without a site.
#[test]
fn the_names_that_stay_are_counted_without_a_site_too() {
    let (_dir, db) = db();
    let person = db
        .create_user("bare", UserKind::Person, Role::User, None, NOW)
        .unwrap();
    let held = |dry_run| gone(delete(&db, "bare", dry_run)).held_names;
    assert_eq!(held(true), 0);
    db.lock()
        .unwrap()
        .execute_batch(&format!(
            "INSERT INTO zones (id, dns_name, enabled, hosting_roles, accounts_only, anonymous_hosting,
                                public_sites, interstitial, managed, created_at, updated_at)
             VALUES (7, 'sites.example.net', 1, 'user', 0, 0, 1, 1, 0, 1, 1);
             INSERT INTO site_name_holds (site_base, name, owner_id, held_until)
             VALUES ('sites.example.net', 'ended', {id}, {NOW}),
                    ('sites.example.net', 'held', {id}, {later}),
                    ('sites.example.net', 'of-nobody', NULL, {later});",
            id = person.id,
            later = NOW + 1,
        ))
        .unwrap();
    assert_eq!(held(true), 1);
    db.lock()
        .unwrap()
        .execute_batch(&format!(
            "INSERT INTO sites (zone_id, name, chosen, owner_id, visibility, created_at, updated_at, first_published_at)
             VALUES (7, 'chosen', 1, {id}, 'internal', 1, 1, 1), (7, 'drawn', 0, {id}, 'internal', 1, 1, 1),
                    (7, 'unused', 1, {id}, 'internal', 1, 1, NULL);",
            id = person.id,
        ))
        .unwrap();
    assert_eq!(held(true), 2);
    assert_eq!(held(false), 2);
}

/// What an account can have of sites, whether it means files, and the statements that make it; `{id}` is the account and `{n}`
/// a number of its own.
const HOSTED: [(&str, bool, &str); 11] = [
    (
        "nothing but a name",
        false,
        "INSERT INTO sites (zone_id, name, chosen, owner_id, visibility, created_at, updated_at)
         VALUES (7, 's{n}', 1, {id}, 'internal', 1, 1)",
    ),
    (
        "a new version, even an empty one",
        true,
        "INSERT INTO sites (id, zone_id, name, chosen, owner_id, visibility, created_at, updated_at)
         VALUES ({n}, 7, 's{n}', 1, {id}, 'internal', 1, 1);
         INSERT INTO site_drafts (site_id, draft, state, created_at, updated_at)
         VALUES ({n}, printf('%032x', {n}), 'draft', 1, 1)",
    ),
    (
        "a first version that is being published",
        true,
        "INSERT INTO sites (id, zone_id, name, chosen, owner_id, visibility, created_at, updated_at)
         VALUES ({n}, 7, 's{n}', 1, {id}, 'internal', 1, 1);
         INSERT INTO site_drafts (site_id, draft, state, files, created_at, updated_at)
         VALUES ({n}, printf('%032x', {n}), 'publishing', 1, 1, 1)",
    ),
    (
        "a published site",
        true,
        "INSERT INTO sites (zone_id, name, chosen, owner_id, visibility, created_at, updated_at, state, files)
         VALUES (7, 's{n}', 1, {id}, 'internal', 1, 1, 'published', 1)",
    ),
    (
        "a site that is offline",
        true,
        "INSERT INTO sites (zone_id, name, chosen, owner_id, visibility, created_at, updated_at, state, files)
         VALUES (7, 's{n}', 1, {id}, 'internal', 1, 1, 'unpublished', 1)",
    ),
    (
        "a site whose time is over",
        true,
        "INSERT INTO sites (zone_id, name, chosen, owner_id, visibility, created_at, updated_at, state, expires_at, grace_from)
         VALUES (7, 's{n}', 1, {id}, 'internal', 1, 1, 'expired', 1, 1)",
    ),
    (
        "a site that this version cannot read",
        true,
        "PRAGMA ignore_check_constraints = ON;
         INSERT INTO sites (zone_id, name, chosen, owner_id, visibility, created_at, updated_at, state)
         VALUES (7, 's{n}', 1, {id}, 'internal', 1, 1, 'later');
         PRAGMA ignore_check_constraints = OFF",
    ),
    (
        "a deleted site whose files wait",
        true,
        "INSERT INTO site_removals (site_base, name, owner_id, requested_at)
         VALUES ('sites.example.net', 's{n}', {id}, 1)",
    ),
    (
        "a dropped version whose files wait",
        true,
        "INSERT INTO site_removals (draft, owner_id, requested_at) VALUES (printf('%032x', {n}), {id}, 1)",
    ),
    (
        "files of nobody that wait",
        false,
        "INSERT INTO site_removals (site_base, name, requested_at) VALUES ('sites.example.net', 's{n}', 1)",
    ),
    (
        "a name that is held",
        false,
        "INSERT INTO site_name_holds (site_base, name, owner_id, held_until)
         VALUES ('sites.example.net', 's{n}', {id}, 9000000000000)",
    ),
];

/// An instance with an admin, the person `wanda`, a zone, and another person with a published site.
fn hosting() -> (tempfile::TempDir, Database, User) {
    let (dir, db) = db();
    let _root = fill(&db, ROOT, Role::Admin, 100);
    let person = |name: &str| {
        db.create_user(name, UserKind::Person, Role::User, None, NOW)
            .unwrap()
    };
    let (wanda, other) = (person(WANDA), person("other"));
    db.lock()
        .unwrap()
        .execute_batch(
            "INSERT INTO zones (id, dns_name, enabled, hosting_roles, accounts_only, anonymous_hosting,
                                public_sites, interstitial, managed, created_at, updated_at)
             VALUES (7, 'sites.example.net', 1, 'user', 0, 0, 1, 1, 0, 1, 1);",
        )
        .unwrap();
    host(&db, other.id, 90, 3);
    host(&db, other.id, 91, 7);
    (dir, db, wanda)
}

/// Gives the account the entry `which` of [`HOSTED`].
fn host(db: &Database, id: i64, n: usize, which: usize) {
    let statements = HOSTED[which]
        .2
        .replace("{id}", &id.to_string())
        .replace("{n}", &n.to_string());
    db.lock().unwrap().execute_batch(&statements).unwrap();
}

fn delete_with(db: &Database, id: Option<i64>, files: SiteFiles, dry_run: bool) -> PersonDeletion {
    match id {
        Some(id) => db.delete_own_account(id, &NOBODY, files, &ctx(dry_run)),
        None => db.delete_person(&login(WANDA), None, &NOBODY, files, &ctx(dry_run)),
    }
    .unwrap()
}

/// #527: while nobody deletes files, an account that has any stays, and nothing of it changes. All others go.
#[test]
fn no_account_with_files_goes_while_nobody_deletes_them() {
    for (which, (what, has_files, _statements)) in HOSTED.into_iter().enumerate() {
        for by_owner in [true, false] {
            let (_dir, db, wanda) = hosting();
            host(&db, wanda.id, 50, which);
            let who = by_owner.then_some(wanda.id);
            let before = everything(&db);
            for dry_run in [true, false, true] {
                if has_files {
                    assert_eq!(
                        delete_with(&db, who, SiteFiles::Stay, dry_run),
                        PersonDeletion::FilesRemain,
                        "{what}"
                    );
                    assert!(everything(&db) == before, "{what}: something changed");
                }
            }
            // Hosting is on again; or there was nothing in the way.
            let files = if has_files {
                SiteFiles::Go
            } else {
                SiteFiles::Stay
            };
            for dry_run in [true, false] {
                let _gone = gone(delete_with(&db, who, files, dry_run));
                assert_eq!(db.user(wanda.id).unwrap().is_some(), dry_run, "{what}");
            }
        }
    }
}

/// The other way out: the files are gone, and nothing waits any more.
#[test]
fn an_account_goes_once_its_files_are_gone() {
    let (_dir, db, wanda) = hosting();
    host(&db, wanda.id, 50, 7);
    host(&db, wanda.id, 51, 8);
    let of_wanda = "SELECT id FROM site_removals WHERE owner_id = ?1 ORDER BY id";
    let ids: Vec<i64> = {
        let conn = db.lock().unwrap();
        let mut statement = conn.prepare(of_wanda).unwrap();
        let rows = statement.query_map([wanda.id], |row| row.get(0)).unwrap();
        rows.collect::<Result<_, _>>().unwrap()
    };
    assert_eq!(ids.len(), 2);
    for id in ids {
        assert_eq!(
            delete_with(&db, None, SiteFiles::Stay, false),
            PersonDeletion::FilesRemain
        );
        assert!(db.removal_done(id).unwrap());
    }
    let _gone = gone(delete_with(&db, None, SiteFiles::Stay, false));
}

/// Every other refusal comes first: what the caller can do something about, before what needs the operator.
#[test]
fn files_are_the_last_reason_to_refuse_a_deletion() {
    let (_dir, db) = db();
    // Each of `fill` has a site with files.
    let root = fill(&db, ROOT, Role::Admin, 100);
    let own = |id, preconditions: &Preconditions| {
        db.delete_own_account(id, preconditions, SiteFiles::Stay, &ctx(false))
            .unwrap()
    };
    let by_admin = |own_id, preconditions: &Preconditions| {
        let name = login(ROOT);
        db.delete_person(&name, own_id, preconditions, SiteFiles::Stay, &ctx(false))
            .unwrap()
    };
    let stale = Preconditions {
        if_match: Some(stuffcloud_core::etag::Condition::parse("\"other\"").unwrap()),
        if_none_match: None,
    };
    assert_eq!(own(root.id, &stale), PersonDeletion::PreconditionFailed);
    assert_eq!(by_admin(None, &stale), PersonDeletion::PreconditionFailed);
    assert_eq!(by_admin(Some(root.id), &NOBODY), PersonDeletion::OwnAccount);
    assert_eq!(own(root.id, &NOBODY), PersonDeletion::LastAdmin);
    assert_eq!(by_admin(None, &NOBODY), PersonDeletion::LastAdmin);
    let _wanda = fill(&db, WANDA, Role::Admin, 1);
    assert_eq!(own(root.id, &NOBODY), PersonDeletion::FilesRemain);
    assert_eq!(by_admin(None, &NOBODY), PersonDeletion::FilesRemain);
    // Disabling ends what the account can do, not what it has.
    let off = AdminAccountSpec {
        role: Role::User,
        state: AccountState::Disabled,
    };
    let _written = db
        .put_person(&login(ROOT), off, None, &NOBODY, &ctx(false))
        .unwrap();
    assert_eq!(by_admin(None, &NOBODY), PersonDeletion::FilesRemain);
}

#[test]
fn the_last_usable_admin_stays_and_no_admin_deletes_the_own_account_as_one() {
    let (_dir, db) = db();
    let root = fill(&db, ROOT, Role::Admin, 100);
    assert_eq!(delete(&db, ROOT, false), PersonDeletion::LastAdmin);
    assert_eq!(
        db.delete_own_account(root.id, &NOBODY, SiteFiles::Go, &ctx(false))
            .unwrap(),
        PersonDeletion::LastAdmin
    );
    assert_eq!(delete(&db, ROOT, true), PersonDeletion::LastAdmin);
    let wanda = fill(&db, WANDA, Role::Admin, 1);
    assert_eq!(
        db.delete_person(
            &login(WANDA),
            Some(wanda.id),
            &NOBODY,
            SiteFiles::Go,
            &ctx(false)
        )
        .unwrap(),
        PersonDeletion::OwnAccount
    );
    let service = db
        .create_user("robot", UserKind::Service, Role::Admin, None, NOW)
        .unwrap();
    // As its owner it goes, now that there is another one; its service accounts are named, and stay.
    let deleted = gone(
        db.delete_own_account(wanda.id, &NOBODY, SiteFiles::Go, &ctx(false))
            .unwrap(),
    );
    assert_eq!(deleted.service_accounts_to_check, ["robot"]);
    assert!(!deleted.service_token_untold);
    assert!(deleted.leaves_service_accounts());
    assert_eq!(db.user(service.id).unwrap(), Some(service));
    assert_eq!(delete(&db, ROOT, false), PersonDeletion::LastAdmin);
}

/// #445: the mail about a token of a service account went with the account that was to get it. The token may do no
/// more than the role `user`, so its account is not one to check for its rights.
#[test]
fn a_mail_about_a_service_token_that_was_not_sent_is_not_forgotten() {
    let (_dir, db) = db();
    let _root = fill(&db, ROOT, Role::Admin, 100);
    let wanda = fill(&db, WANDA, Role::Admin, 1);
    let _rows = db
        .lock()
        .unwrap()
        .execute(
            "INSERT INTO sign_in_changes (user_id, kind, at, mail) VALUES (?1, ?2, ?3, 1)",
            params![wanda.id, "service_token_created", NOW],
        )
        .unwrap();
    for dry_run in [true, false] {
        let deleted = gone(delete(&db, WANDA, dry_run));
        assert_eq!(deleted.service_accounts_to_check, [""; 0]);
        assert!(deleted.service_token_untold, "{dry_run}");
        assert!(deleted.leaves_service_accounts(), "{dry_run}");
    }
}

#[test]
fn a_disabled_admin_can_be_deleted_whoever_is_left() {
    let (_dir, db) = db();
    let _root = fill(&db, ROOT, Role::Admin, 100);
    let _wanda = fill(&db, WANDA, Role::Admin, 1);
    let off = AdminAccountSpec {
        role: Role::Admin,
        state: AccountState::Disabled,
    };
    let _written = db
        .put_person(&login(WANDA), off, None, &NOBODY, &ctx(false))
        .unwrap();
    let _gone = gone(
        db.delete_person(&login(WANDA), None, &NOBODY, SiteFiles::Go, &ctx(false))
            .unwrap(),
    );
}

/// What a token of the account made for others goes with it.
#[test]
fn tokens_that_its_tokens_made_go_too() {
    let (_dir, db) = db();
    let root = fill(&db, ROOT, Role::Admin, 100);
    let wanda = fill(&db, WANDA, Role::Admin, 1);
    let own = db.tokens_of(wanda.id, NOW).unwrap().remove(0);
    let _rows = db
        .lock()
        .unwrap()
        .execute(
            "INSERT INTO api_tokens (user_id, name, token_hash, prefix, scopes, created_at, updated_at,
                                     issued_by_token_id)
             VALUES (?1, 'child', ?2, 'sct_childchi', '', 1, 1, ?3)",
            params![
                root.id,
                &token_hash(&Token::from_bytes([250; 32]))[..],
                own.id
            ],
        )
        .unwrap();
    let deleted = gone(delete(&db, WANDA, false));
    assert_eq!(deleted.ended.tokens, 2);
    let names: Vec<&str> = deleted
        .revoked
        .iter()
        .map(|token| token.name.as_str())
        .collect();
    assert_eq!(names, ["personal-wanda-laptop", "child"]);
    assert_eq!(db.tokens_of(root.id, NOW).unwrap().len(), 1);
}

fn session(db: &Database, user: &User, byte: u8) -> Credential {
    let timeouts = Timeouts {
        idle_ms: 1_000_000,
        absolute_ms: 10_000_000,
    };
    let hash = token_hash(&Token::from_bytes([byte; 32]));
    let session = db
        .create_session(
            &NewSession {
                user_id: user.id,
                token_hash: hash,
                csrf_hash: hash,
                replaces: None,
                max_per_user: None,
            },
            &timeouts,
            NOW,
        )
        .unwrap();
    Credential::Session(crate::ActingSession {
        id: session.id,
        token_hash: hash,
        expires_at: NOW + 1_000_000,
        held: stuffcloud_core::policy::Hold::None,
    })
}

/// A request of the account that was let in before the deletion writes nothing after it, and neither does
/// one for an account that took the name.
#[test]
fn a_request_from_before_the_deletion_does_nothing_after_it() {
    let (_dir, db) = db();
    let _root = fill(&db, ROOT, Role::Admin, 100);
    let wanda = fill(&db, WANDA, Role::User, 1);
    let acting = db.acting_as(session(&db, &wanda, 200), NOW);
    let _gone = gone(delete(&db, WANDA, false));
    let newcomer = db
        .create_user(WANDA, UserKind::Person, Role::User, None, NOW)
        .unwrap();
    assert_ne!(newcomer.id, wanda.id);
    let ended = |error: DbError| matches!(error, DbError::CredentialEnded(CredentialKind::Session));
    assert!(ended(
        acting
            .delete_own_account(wanda.id, &NOBODY, SiteFiles::Go, &ctx(false))
            .unwrap_err()
    ));
    assert!(ended(
        acting.export_account(wanda.id, &ctx(false)).unwrap_err()
    ));
    assert!(ended(acting.remove_traces(NOW).unwrap_err()));
    let written = acting.put_token(
        wanda.id,
        "late",
        &TokenFields {
            scopes: Scopes::none(),
            expires_at: None,
            issued_by: None,
        },
        &IssuedSecret {
            hash: token_hash(&Token::from_bytes([201; 32])),
            prefix: "sct_00000000".to_owned(),
        },
        &NOBODY,
        &ctx(false),
    );
    assert!(ended(written.unwrap_err()));
}

#[test]
fn a_newcomer_with_the_name_and_address_has_nothing_of_the_old_account() {
    let (_dir, db) = db();
    let _root = fill(&db, ROOT, Role::Admin, 100);
    let old = fill(&db, WANDA, Role::User, 1);
    let _gone = gone(delete(&db, WANDA, false));
    let newcomer = db
        .create_user(WANDA, UserKind::Person, Role::User, None, NOW + 5)
        .unwrap();
    assert!(newcomer.id > old.id);
    let _rows = db
        .lock()
        .unwrap()
        .execute(
            "UPDATE users SET email = ?1 WHERE id = ?2",
            params![format!("{WANDA}@example.org"), newcomer.id],
        )
        .unwrap();
    for table in TABLES.iter().filter(|table| table.name != "users") {
        assert!(
            matches!(rows_of(&db, table, newcomer.id), None | Some(0)),
            "{}",
            table.name
        );
    }
    let before = i64::try_from(db.audit_log().unwrap().len()).unwrap() + 1;
    let rows = db.account_audit_page(newcomer.id, before).unwrap().entries;
    let actions: Vec<&str> = rows.iter().map(|row| row.action.as_str()).collect();
    assert_eq!(actions, ["user.created"]);
}

/// The deletions written, rebuilt after and removed, and when the last rebuild began.
fn counts(db: &Database) -> [i64; 4] {
    let conn = db.lock().unwrap();
    [
        TRACES_WRITTEN,
        TRACES_REBUILT,
        TRACES_REMOVED,
        REBUILD_BEGUN,
    ]
    .map(|name| number(&conn, name).unwrap())
}

/// Makes a person and deletes them.
fn pass_through(db: &Database, name: &str) {
    let _person = db
        .create_user(name, UserKind::Person, Role::User, None, NOW)
        .unwrap();
    let _gone = gone(delete(db, name, false));
}

#[test]
fn the_file_is_rebuilt_once_for_all_deletions_and_at_most_once_an_hour() {
    let (dir, db) = db();
    assert_eq!(db.remove_traces(NOW).unwrap(), Traces::Gone);
    assert_eq!(counts(&db), [0, 0, 0, 0], "nothing to do");
    pass_through(&db, "first-person");
    pass_through(&db, "second-person");
    assert_eq!(db.remove_traces(NOW).unwrap(), Traces::Gone);
    assert_eq!(counts(&db), [2, 2, 2, NOW]);
    pass_through(&db, "third-person");
    let last = NOW + REBUILD_PAUSE_MS - 1;
    for now in [NOW, last] {
        assert_eq!(db.remove_traces(now).unwrap(), Traces::Waiting);
        assert_eq!(counts(&db), [3, 2, 2, NOW]);
    }
    let third = ["third-person".to_owned()];
    assert_ne!(
        found_in_files(dir.path(), &third, &[]),
        Vec::<String>::new()
    );
    assert_eq!(db.remove_traces(last + 1).unwrap(), Traces::Gone);
    assert_eq!(counts(&db), [3, 3, 3, last + 1]);
    assert_eq!(
        found_in_files(dir.path(), &third, &[]),
        Vec::<String>::new()
    );
    // A rebuild from the future is one before the clock was set back.
    pass_through(&db, "fourth-person");
    assert_eq!(db.remove_traces(NOW).unwrap(), Traces::Gone);
    assert_eq!(counts(&db), [4, 4, 4, NOW]);
    assert_eq!(REBUILD_PAUSE_MS, 3_600_000);
}

/// #49: the names of the sites outlive the account until their files are gone, or the hold is over. The rebuild after the
/// deletion comes too early for them, so there is another one after they went.
#[test]
fn the_names_that_stayed_leave_the_file_once_they_go() {
    let (dir, db) = db();
    let _root = fill(&db, ROOT, Role::Admin, 100);
    let person = db
        .create_user("bare", UserKind::Person, Role::User, None, NOW)
        .unwrap();
    db.lock()
        .unwrap()
        .execute_batch(&format!(
            "INSERT INTO site_removals (site_base, name, owner_id, requested_at)
             VALUES ('example.net', 'zebra-one', {id}, 1), ('example.net', 'zebra-two', {id}, 1),
                    ('example.net', 'zebra-three', {id}, 1);
             INSERT INTO site_name_holds (site_base, name, owner_id, held_until)
             VALUES ('example.net', 'zebra-four', {id}, {});",
            NOW + 5,
            id = person.id,
        ))
        .unwrap();
    let names = |numbers: &[&str]| -> Vec<String> {
        numbers.iter().map(|n| format!("zebra-{n}")).collect()
    };
    let removal = |name: &str| {
        let entries = db.site_removals(0, 99).unwrap().into_iter();
        let mut of_name = entries.filter(|entry| {
            let site = entry.site.as_ref();
            site.is_some_and(|(_base, found)| found == name)
        });
        of_name.next().unwrap().id
    };

    // While the account is there, nothing of a deleted one is left behind.
    assert!(db.removal_done(removal("zebra-three")).unwrap());
    assert_eq!(counts(&db)[0], 0);
    assert_eq!(db.purge_ended_name_holds(NOW).unwrap(), 0);
    assert_eq!(counts(&db)[0], 0);

    let _gone = gone(delete(&db, "bare", false));
    assert_eq!(db.remove_traces(NOW).unwrap(), Traces::Gone);
    assert_eq!(counts(&db), [1, 1, 1, NOW]);

    let first = removal("zebra-one");
    assert!(db.removal_done(first).unwrap());
    assert_eq!(counts(&db)[0], 2);
    // There is nothing more to count: it was gone.
    assert!(!db.removal_done(first).unwrap());
    assert_eq!(counts(&db)[0], 2);
    assert!(db.removal_done(removal("zebra-two")).unwrap());
    assert_eq!(db.remove_traces(NOW + 1).unwrap(), Traces::Waiting);
    assert_ne!(
        found_in_files(dir.path(), &names(&["one", "two"]), &[]),
        Vec::<String>::new()
    );
    let next = NOW + REBUILD_PAUSE_MS;
    assert_eq!(db.remove_traces(next).unwrap(), Traces::Gone);
    assert_eq!(
        found_in_files(dir.path(), &names(&["one", "two", "three"]), &[]),
        Vec::<String>::new()
    );

    // So for the name that nobody could have for a while.
    let hold = NOW + 5;
    assert_eq!(db.purge_ended_name_holds(hold - 1).unwrap(), 0);
    assert_eq!(counts(&db), [3, 3, 3, next]);
    assert_eq!(db.purge_ended_name_holds(hold).unwrap(), 1);
    assert_eq!(counts(&db)[0], 4);
    let last = next + REBUILD_PAUSE_MS;
    assert_eq!(db.remove_traces(last).unwrap(), Traces::Gone);
    assert_eq!(
        found_in_files(dir.path(), &names(&["four"]), &[]),
        Vec::<String>::new()
    );
}

#[test]
fn a_log_that_somebody_reads_is_emptied_later_without_another_rebuild() {
    let (dir, db) = db();
    pass_through(&db, "first-person");
    db.lock()
        .unwrap()
        .busy_timeout(std::time::Duration::ZERO)
        .unwrap();
    let mut reader = Connection::open(dir.path().join("personal.sqlite3")).unwrap();
    {
        let tx = reader.transaction().unwrap();
        let _rows: i64 = tx
            .query_row("SELECT COUNT(*) FROM users", [], |row| row.get(0))
            .unwrap();
        for now in [NOW, NOW + 1, NOW + 2] {
            assert_eq!(db.remove_traces(now).unwrap(), Traces::Held);
            assert_eq!(counts(&db), [1, 1, 0, NOW]);
        }
        pass_through(&db, "second-person");
        assert_eq!(db.remove_traces(NOW + 3).unwrap(), Traces::Held);
    }
    drop(reader);
    let names = ["first-person", "second-person"].map(str::to_owned);
    // The log goes, and with it the first one; the second waits for its rebuild.
    assert_eq!(db.remove_traces(NOW + 4).unwrap(), Traces::Waiting);
    assert_eq!(counts(&db), [2, 1, 1, NOW]);
    assert_eq!(
        found_in_files(dir.path(), &names[..1], &[]),
        Vec::<String>::new()
    );
    assert_eq!(
        db.remove_traces(NOW + REBUILD_PAUSE_MS).unwrap(),
        Traces::Gone
    );
    assert_eq!(counts(&db), [2, 2, 2, NOW + REBUILD_PAUSE_MS]);
    assert_eq!(
        found_in_files(dir.path(), &names, &[]),
        Vec::<String>::new()
    );
}

/// A rebuild that fails, or takes the process with it, is not the first thing the next run does again.
#[cfg(unix)]
#[test]
fn a_rebuild_that_failed_waits_too() {
    let (dir, db) = db();
    pass_through(&db, "first-person");
    // The open files work on without their directory, but there is no place for the copy.
    std::fs::remove_dir_all(dir.path()).unwrap();
    let _error = db.remove_traces(NOW).unwrap_err();
    assert_eq!(counts(&db), [1, 0, 0, NOW]);
    assert_eq!(db.remove_traces(NOW + 1).unwrap(), Traces::Waiting);
    assert!(db.remove_traces(NOW + REBUILD_PAUSE_MS).is_err());
}

crate::tests::database_proptest! {
    #![cases(24)]

    /// Whatever an account has: it is refused exactly when its deletion would leave a note about files, and a deletion that
    /// goes through leaves none that was not there.
    #[test]
    fn an_account_is_refused_exactly_when_it_would_leave_files(
        has in proptest::collection::btree_set(0..HOSTED.len(), 0..5),
    ) {
        let (_dir, db, wanda) = hosting();
        let notes = || db.waiting_removals().unwrap().count;
        // Those of the other accounts, and the one of nobody.
        let others = notes().saturating_add(u64::from(has.contains(&9)));
        for which in &has {
            host(&db, wanda.id, which.saturating_add(50), *which);
        }
        let outcome = delete_with(&db, None, SiteFiles::Stay, false);
        let refused = outcome == PersonDeletion::FilesRemain;
        if refused {
            let _gone = gone(delete_with(&db, None, SiteFiles::Go, false));
        }
        prop_assert_eq!(notes() > others, refused);
        prop_assert_eq!(has.iter().any(|which| HOSTED[*which].1), refused);
        prop_assert_eq!(db.user(wanda.id).unwrap(), None);
    }

    /// Whoever deletes whom, as the operator, an admin or oneself, in any order: a usable admin is left, and a
    /// refusal or a dry run deletes nobody.
    #[test]
    fn no_order_of_deletions_takes_the_last_admin(
        admins in proptest::collection::vec(any::<bool>(), 4),
        steps in proptest::collection::vec((0..5_usize, 0..3_u8, any::<bool>()), 1..12),
    ) {
        let (_dir, db) = db();
        let mut left: std::collections::BTreeMap<usize, (User, bool)> = (0_u8..)
            .zip(std::iter::once(&true).chain(&admins))
            .enumerate()
            .map(|(index, (byte, admin))| {
                let role = if *admin { Role::Admin } else { Role::User };
                (index, (fill(&db, &format!("person-{index}"), role, byte.wrapping_mul(12)), *admin))
            })
            .collect();
        for (who, how, dry_run) in steps {
            let name = format!("person-{who}");
            let known = left.get(&who).cloned();
            let outcome = match (how, &known) {
                (0, Some((user, _))) => db.delete_own_account(user.id, &NOBODY, SiteFiles::Go, &ctx(dry_run)).unwrap(),
                (1, Some((user, _))) => db
                    .delete_person(&login(&name), Some(user.id), &NOBODY, SiteFiles::Go, &ctx(dry_run))
                    .unwrap(),
                _ => delete(&db, &name, dry_run),
            };
            let usable = left.values().filter(|(_, admin)| *admin).count();
            match known {
                None => prop_assert!(outcome == PersonDeletion::NotFound),
                Some(_) if how == 1 => prop_assert!(outcome == PersonDeletion::OwnAccount),
                Some((_, true)) if usable == 1 => {
                    prop_assert!(outcome == PersonDeletion::LastAdmin);
                }
                Some(_) => {
                    prop_assert!(matches!(outcome, PersonDeletion::Deleted(_)));
                    if !dry_run {
                        let _gone = left.remove(&who);
                    }
                }
            }
            for index in 0..5 {
                let there = db.person(&login(&format!("person-{index}"))).unwrap().is_some();
                prop_assert_eq!(there, left.contains_key(&index));
            }
            prop_assert!(another_usable_admin(&db.lock().unwrap(), 0).unwrap());
        }
    }
}
