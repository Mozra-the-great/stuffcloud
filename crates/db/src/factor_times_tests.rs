//! Tests of [`crate::factor_times`]: when the time runs, what is over then, who is locked for it and who releases them.

use stuffcloud_core::body::canonical;
use stuffcloud_core::required_factor::RequiredFor;
use stuffcloud_core::session::{HOUR_MS, Role, Timeouts};
use stuffcloud_core::token::Token;
use stuffcloud_core::totp::{Secret, code_at, step_at};

use super::*;
use crate::store::{Preconditions, PutOutcome};
use crate::{
    ActingSession, CheckedLogin, Confirmation, Credential, NewSession, PasswordLogin, Session,
    SessionLookup, TokenHash, token_hash,
};

const T: Timeouts = Timeouts {
    idle_ms: 1_000 * HOUR_MS,
    absolute_ms: 10_000 * HOUR_MS,
};
const NOW: i64 = 1_763_510_400_000;
const DAY: i64 = 24 * HOUR_MS;

/// An instance whose app has a look every hour.
struct App {
    _dir: tempfile::TempDir,
    db: Database,
    now: i64,
}

impl App {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let db = crate::tests::migrated(&dir.path().join("times.sqlite3"));
        Self {
            _dir: dir,
            db,
            now: NOW,
        }
    }

    /// Everybody has to set one up within `days`.
    fn asks(&self, required_for: RequiredFor, days: u16) {
        let _demand = self.put(required_for, days);
    }

    fn put(&self, required_for: RequiredFor, deadline_days: u16) -> crate::FactorDemand {
        let body = canonical(&RequiredFactor {
            required_for,
            deadline_days,
        });
        let outcome = self
            .db
            .put(
                "settings",
                RequiredFactor::GROUP,
                &body,
                &Preconditions::default(),
                &self.ctx(false),
            )
            .unwrap();
        let PutOutcome::Written(written) = outcome else {
            panic!("the group was not written");
        };
        written.factor_demand.unwrap()
    }

    fn ctx(&self, dry_run: bool) -> WriteContext {
        WriteContext {
            now: self.now,
            actor: None,
            dry_run,
        }
    }

    fn person(&self, login: &str, role: Role) -> i64 {
        let id = self
            .db
            .create_user(login, UserKind::Person, role, None, self.now)
            .unwrap()
            .id;
        let _ended = self
            .db
            .set_password(id, "a stored hash", None, self.now)
            .unwrap();
        id
    }

    fn pass(&self) -> FactorPass {
        self.db.settle_factor_times(self.now).unwrap()
    }

    /// The app runs for `ms`, in steps of an hour at most. Returns the sum of what the passes said.
    fn run(&mut self, ms: i64) -> FactorPass {
        let end = self.now.saturating_add(ms);
        let mut sum = FactorPass::default();
        while self.now < end {
            self.now = end.min(self.now.saturating_add(HOUR_MS));
            let pass = self.pass();
            sum.begun = sum.begun.saturating_add(pass.begun);
            sum.over = sum.over.saturating_add(pass.over);
        }
        sum
    }

    fn hold(&self, id: i64) -> Hold {
        hold_of(&self.db.lock().unwrap(), id).unwrap()
    }

    fn left(&self, id: i64) -> Option<i64> {
        deadline_of(&self.db.lock().unwrap(), id)
            .unwrap()
            .map(|deadline| deadline.left)
    }

    fn add_app(&self, id: i64) {
        let secret = Secret::from_bytes(*b"12345678901234567890");
        let code = code_at(&secret, u64::try_from(step_at(self.now / 1000)).unwrap());
        let _started = self.db.begin_totp(id, &secret, None, self.now).unwrap();
        assert!(matches!(
            self.db
                .confirm_totp(id, &code, &[], None, None, self.now)
                .unwrap(),
            Confirmation::Confirmed { .. }
        ));
    }

    fn drop_app(&self, id: i64) {
        assert!(self.db.reset_second_factor(id, self.now).unwrap());
    }

    fn release(&self, login: &str) -> FactorRelease {
        self.db
            .release_factor_time(&Login::parse(login).unwrap(), None, &self.ctx(false))
            .unwrap()
    }

    fn session(&self, user_id: i64, byte: u8) -> Session {
        self.db
            .create_session(&new_session(user_id, byte), &T, self.now)
            .unwrap()
    }

    fn actions(&self) -> Vec<String> {
        self.db
            .audit_log()
            .unwrap()
            .into_iter()
            .map(|entry| entry.action)
            .collect()
    }

    fn count(&self, action: &str) -> usize {
        self.actions().iter().filter(|said| *said == action).count()
    }
}

fn new_session(user_id: i64, byte: u8) -> NewSession {
    NewSession {
        user_id,
        token_hash: hash(byte),
        csrf_hash: hash(byte.wrapping_add(100)),
        replaces: None,
        max_per_user: None,
    }
}

fn hash(byte: u8) -> TokenHash {
    token_hash(&Token::from_bytes([byte; 32]))
}

/// Both sides of the end, for an account from before the setting and one from after it.
#[test]
fn the_time_is_over_exactly_at_its_end() {
    let mut app = App::new();
    let alice = app.person("alice", Role::User);
    assert_eq!(app.run(2 * HOUR_MS), FactorPass::default());
    assert_eq!(app.left(alice), None, "nobody asks");
    app.asks(RequiredFor::Everybody, 1);
    assert_eq!(app.left(alice), Some(DAY), "before the first pass");
    assert_eq!(app.pass(), FactorPass { begun: 1, over: 0 });
    assert_eq!(app.pass(), FactorPass::default(), "it begins once");
    let bob = app.person("bob", Role::User);
    assert_eq!(app.run(HOUR_MS), FactorPass { begun: 1, over: 0 });
    assert_eq!(app.left(alice), Some(DAY - HOUR_MS));
    assert_eq!(app.left(bob), Some(DAY));
    assert_eq!(app.run(DAY - HOUR_MS - 1), FactorPass::default());
    assert_eq!(app.left(alice), Some(1));
    assert_eq!(app.hold(alice), Hold::SettingUp);
    assert_eq!(app.count(FACTOR_TIME_OVER), 0);
    assert_eq!(app.run(1), FactorPass { begun: 0, over: 1 });
    assert_eq!(app.left(alice), Some(0));
    assert_eq!(app.hold(alice), Hold::Locked);
    assert_eq!(app.hold(bob), Hold::SettingUp);
    assert_eq!(app.count(FACTOR_TIME_OVER), 1);
    // It is said once.
    assert_eq!(app.run(HOUR_MS - 1), FactorPass::default());
    assert_eq!(app.run(1), FactorPass { begun: 0, over: 1 });
    assert_eq!(app.hold(bob), Hold::Locked);
    assert_eq!(app.run(3 * DAY), FactorPass::default());
    assert_eq!(app.count(FACTOR_TIME_OVER), 2);
}

/// No reading of a wrong clock, and no time in which the app was off, takes more than an hour from anybody.
#[test]
fn a_wrong_clock_locks_nobody() {
    let mut app = App::new();
    let alice = app.person("alice", Role::User);
    app.asks(RequiredFor::Everybody, 1);
    let _begun = app.pass();
    let right = app.now;
    for wrong in [right + 4_000 * DAY, right - 4_000 * DAY, 0, right] {
        app.now = wrong;
        let _pass = app.pass();
        assert_eq!(app.hold(alice), Hold::SettingUp);
    }
    assert!(app.left(alice).unwrap() >= DAY - 4 * HOUR_MS);
    // Off for a year.
    app.now = right + 365 * DAY;
    let before = app.left(alice).unwrap();
    let _pass = app.pass();
    assert_eq!(before - app.left(alice).unwrap(), HOUR_MS);
}

/// Removing the factor and setting it up again gives nothing back, unless the account had one for the whole time.
#[test]
fn a_factor_for_a_moment_extends_nothing() {
    let mut app = App::new();
    let alice = app.person("alice", Role::User);
    app.asks(RequiredFor::Everybody, 1);
    let _pass = app.pass();
    let _pass = app.run(20 * HOUR_MS);
    app.add_app(alice);
    assert_eq!(app.hold(alice), Hold::None);
    let _pass = app.pass();
    // The passes here are an hour apart, and the next one notices that the factor is gone.
    let _pass = app.run(DAY - 2 * HOUR_MS);
    app.drop_app(alice);
    assert_eq!(app.left(alice), Some(4 * HOUR_MS));
    let _pass = app.run(HOUR_MS);
    let left = app.left(alice).unwrap();
    assert!(left <= 4 * HOUR_MS, "{left}");
    let _pass = app.run(4 * HOUR_MS);
    assert_eq!(app.hold(alice), Hold::Locked);
    // Whoever has had one for the whole time begins anew.
    let _released = app.release("alice");
    let _pass = app.run(20 * HOUR_MS);
    app.add_app(alice);
    let _pass = app.run(DAY + HOUR_MS);
    app.drop_app(alice);
    assert_eq!(app.left(alice), Some(DAY));
    assert_eq!(app.run(HOUR_MS), FactorPass { begun: 1, over: 0 });
}

/// Turning the setting off lets everybody in, and on again does not begin anew at once.
#[test]
fn the_setting_off_and_on() {
    let mut app = App::new();
    let alice = app.person("alice", Role::User);
    app.asks(RequiredFor::Everybody, 1);
    let _pass = app.pass();
    let _pass = app.run(DAY);
    assert_eq!(app.hold(alice), Hold::Locked);
    app.asks(RequiredFor::Nobody, 1);
    assert_eq!(app.hold(alice), Hold::None);
    assert_eq!(app.left(alice), None);
    let _pass = app.run(HOUR_MS);
    let demand = app.put(RequiredFor::Everybody, 1);
    assert_eq!((demand.to_set_up, demand.locked), (1, 1));
    assert_eq!(app.hold(alice), Hold::Locked);
    app.asks(RequiredFor::Nobody, 1);
    let _pass = app.run(DAY + HOUR_MS);
    let demand = app.put(RequiredFor::Everybody, 1);
    assert_eq!((demand.to_set_up, demand.locked), (1, 0));
    assert_eq!(app.left(alice), Some(DAY));
}

/// Another role counts from the next pass on, and stops the count the same way.
#[test]
fn a_new_role_begins_and_stops() {
    let mut app = App::new();
    let _root = app.person("root", Role::Admin);
    let alice = app.person("alice", Role::User);
    app.asks(RequiredFor::Administrators, 1);
    let _pass = app.pass();
    let _pass = app.run(5 * HOUR_MS);
    assert_eq!(app.left(alice), None);
    let role = |role| {
        let _changed = app.db.set_role(alice, role, None, app.now).unwrap();
    };
    role(Role::Admin);
    assert_eq!(app.left(alice), Some(DAY));
    role(Role::User);
    assert_eq!(app.left(alice), None);
}

/// A longer time counts for everybody who is not over it; a shorter one for nobody who has begun.
#[test]
fn a_new_length() {
    let mut app = App::new();
    let alice = app.person("alice", Role::User);
    app.asks(RequiredFor::Everybody, 2);
    let _pass = app.pass();
    let _pass = app.run(DAY);
    app.asks(RequiredFor::Everybody, 1);
    assert_eq!(app.left(alice), Some(DAY));
    let bob = app.person("bob", Role::User);
    let _pass = app.run(HOUR_MS);
    assert_eq!(app.left(bob), Some(DAY));
    assert_eq!(app.left(alice), Some(DAY - HOUR_MS));
    app.asks(RequiredFor::Everybody, 3);
    assert_eq!(app.left(alice), Some(2 * DAY - HOUR_MS), "at once");
    let _pass = app.run(HOUR_MS);
    assert_eq!(app.left(alice), Some(2 * DAY - 2 * HOUR_MS));
    let _pass = app.run(3 * DAY);
    assert_eq!(app.hold(alice), Hold::Locked);
    app.asks(RequiredFor::Everybody, 30);
    let _pass = app.run(HOUR_MS);
    assert_eq!(app.hold(alice), Hold::Locked, "only a release helps");
}

/// While an account is disabled nobody can set its factor up, so its time stands still. That is not the same as lacking nothing:
/// however long it lasts, what is used stays used.
#[test]
fn a_disabled_account_loses_no_time_and_gains_none() {
    let mut app = App::new();
    let _root = app.person("root", Role::Admin);
    let over = app.person("alice", Role::User);
    app.asks(RequiredFor::Everybody, 1);
    let _pass = app.pass();
    let _pass = app.run(4 * HOUR_MS);
    let rest = app.person("bob", Role::User);
    let _pass = app.run(20 * HOUR_MS);
    assert_eq!(app.left(over), Some(0));
    let left = app.left(rest).unwrap();
    assert!(left > 0);
    let disabled = |app: &App, at: Option<i64>| {
        let conn = app.db.lock().unwrap();
        for id in [over, rest] {
            let _rows = conn
                .execute(
                    "UPDATE users SET disabled_at = ?2 WHERE id = ?1",
                    params![id, at],
                )
                .unwrap();
        }
    };
    for wait in [HOUR_MS, 3 * DAY] {
        disabled(&app, Some(1));
        let _pass = app.pass();
        let _pass = app.run(wait);
        assert_eq!((app.left(over), app.left(rest)), (Some(0), Some(left)));
        disabled(&app, None);
        assert_eq!(app.hold(over), Hold::Locked);
        assert_eq!(app.pass(), FactorPass::default(), "nothing begins anew");
        assert_eq!((app.left(over), app.left(rest)), (Some(0), Some(left)));
        assert_eq!(app.hold(over), Hold::Locked);
        assert_eq!(app.hold(rest), Hold::SettingUp);
    }
    // A factor counts as one while the account is disabled, too.
    app.add_app(rest);
    disabled(&app, Some(1));
    let _pass = app.pass();
    let _pass = app.run(DAY);
    app.drop_app(rest);
    assert_eq!(app.left(rest), Some(DAY));
}

#[test]
fn a_release_gives_the_whole_time() {
    let mut app = App::new();
    let alice = app.person("alice", Role::User);
    let robot = app
        .db
        .create_user("robot", UserKind::Service, Role::User, None, NOW)
        .unwrap()
        .id;
    app.asks(RequiredFor::Everybody, 1);
    let _pass = app.pass();
    let _pass = app.run(DAY);
    assert_eq!(app.left(robot), None);
    let login = Login::parse("alice").unwrap();
    let release = |own, dry_run| {
        app.db
            .release_factor_time(&login, own, &app.ctx(dry_run))
            .unwrap()
    };
    assert_eq!(release(Some(alice), false), FactorRelease::OwnAccount);
    let FactorRelease::Released {
        change, account, ..
    } = release(None, true)
    else {
        panic!("not released");
    };
    assert_eq!(change, Change::Updated);
    let deadline = account.factor_deadline.unwrap();
    assert_eq!((deadline.left, deadline.locked), (DAY, false));
    assert_eq!(app.hold(alice), Hold::Locked, "a dry run");
    assert_eq!(app.count(FACTOR_TIME_RELEASED), 0);
    let FactorRelease::Released { change, .. } = release(Some(robot), false) else {
        panic!("not released");
    };
    assert_eq!(change, Change::Updated);
    assert_eq!(app.hold(alice), Hold::SettingUp);
    assert_eq!(app.count(FACTOR_TIME_RELEASED), 1);
    // Nothing is counted yet, so there is nothing to give.
    let FactorRelease::Released { change, .. } = release(None, false) else {
        panic!("not released");
    };
    assert_eq!(change, Change::Unchanged);
    assert_eq!(app.count(FACTOR_TIME_RELEASED), 1);
    assert_eq!(app.release("nobody"), FactorRelease::NotFound);
    assert_eq!(app.release("robot"), FactorRelease::ServiceAccount);
    // The new time ends like the first, and is said again.
    let _pass = app.pass();
    assert_eq!(app.run(DAY - 1).over, 0);
    assert_eq!(app.hold(alice), Hold::SettingUp);
    assert_eq!(app.run(1).over, 1);
    assert_eq!(app.hold(alice), Hold::Locked);
}

/// The sessions of a locked account could only log out. They do not come back to life with the new time.
#[test]
fn a_release_ends_the_sessions_of_a_locked_account_only() {
    let mut app = App::new();
    let _root = app.person("root", Role::Admin);
    let alice = app.person("alice", Role::User);
    app.asks(RequiredFor::Everybody, 1);
    let _pass = app.pass();
    let _one = app.session(alice, 1);
    let _two = app.session(alice, 2);
    let open = |app: &App| {
        [1, 2].map(|byte| {
            matches!(
                app.db.find_session(&hash(byte), &T, app.now).unwrap(),
                SessionLookup::Active(_)
            )
        })
    };
    let ended = |app: &App, dry_run| {
        let login = Login::parse("alice").unwrap();
        match app.db.release_factor_time(&login, None, &app.ctx(dry_run)) {
            Ok(FactorRelease::Released { ended_sessions, .. }) => ended_sessions,
            _ => panic!("not released"),
        }
    };
    let _pass = app.run(DAY - 1);
    assert_eq!(ended(&app, false), 0, "she may be setting one up");
    assert_eq!(open(&app), [true, true]);
    let _pass = app.pass();
    let _pass = app.run(DAY);
    assert_eq!(app.hold(alice), Hold::Locked);
    assert_eq!(ended(&app, true), 2);
    assert_eq!(open(&app), [true, true], "a dry run");
    assert_eq!(app.count(FACTOR_TIME_SESSIONS_ENDED), 0);
    assert_eq!(ended(&app, false), 2);
    assert_eq!(open(&app), [false, false]);
    assert_eq!(app.count(FACTOR_TIME_SESSIONS_ENDED), 1);
}

/// Admins whose time is over at the same moment stay open; with one who is in time they are locked.
#[test]
fn admins_never_lock_the_instance_out() {
    let mut app = App::new();
    let root = app.person("root", Role::Admin);
    let alice = app.person("alice", Role::Admin);
    let user = app.person("bob", Role::User);
    app.asks(RequiredFor::Everybody, 1);
    let _pass = app.pass();
    assert_eq!(app.run(DAY).over, 3);
    assert_eq!(app.hold(root), Hold::SettingUp);
    assert_eq!(app.hold(alice), Hold::SettingUp);
    assert_eq!(app.hold(user), Hold::Locked);
    let _session = app.session(root, 1);
    // One of them sets one up: the other waits for them.
    app.add_app(root);
    assert_eq!(app.hold(root), Hold::None);
    assert_eq!(app.hold(alice), Hold::Locked);
    // Somebody who cannot log in releases nobody.
    let state = |sql: &str| {
        let conn = app.db.lock().unwrap();
        assert_eq!(conn.execute(sql, [root]).unwrap(), 1);
    };
    state("UPDATE users SET disabled_at = 1 WHERE id = ?1");
    assert_eq!(app.hold(alice), Hold::SettingUp);
    state("UPDATE users SET disabled_at = NULL WHERE id = ?1");
    assert_eq!(app.hold(alice), Hold::Locked);
    state("UPDATE users SET role = 'moderator' WHERE id = ?1");
    assert_eq!(app.hold(alice), Hold::SettingUp);
    state("UPDATE users SET role = 'admin' WHERE id = ?1");
    state("DELETE FROM credentials WHERE kind = 'password' AND user_id = ?1");
    assert_eq!(
        app.hold(alice),
        Hold::SettingUp,
        "no usable admin (ADR 0033)"
    );
    // A new admin has time of their own.
    let _carol = app.person("carol", Role::Admin);
    assert_eq!(app.hold(alice), Hold::Locked);
}

/// Neither a login nor a write of a session from before gets through, and both are told apart from the set-up.
#[test]
fn a_locked_account_does_nothing() {
    let app = App::new();
    let _root = app.person("root", Role::Admin);
    let alice = app.person("alice", Role::User);
    app.asks(RequiredFor::Everybody, 1);
    let _pass = app.pass();
    let session = app.session(alice, 1);
    assert_eq!(session.hold, Hold::SettingUp);
    let credential = Credential::Session(ActingSession {
        id: session.id,
        token_hash: session.token_hash,
        expires_at: NOW + T.absolute_ms,
        held: session.hold,
    });
    let write = || {
        let handle = app.db.acting_as(credential.clone(), NOW);
        let result = handle.put(
            "test",
            "x",
            "{}",
            &Preconditions::default(),
            &app.ctx(false),
        );
        (result.map(|_written| ()), handle.lost())
    };
    assert!(write().0.is_ok());
    let count = app.actions().len();
    {
        let conn = app.db.lock().unwrap();
        let _rows = conn
            .execute("UPDATE factor_times SET used_ms = length_ms", [])
            .unwrap();
    }
    let (result, lost) = write();
    assert!(matches!(result, Err(DbError::SecondFactorOverdue)));
    assert_eq!(lost, Some(crate::Lost::SecondFactorTime));
    assert_eq!(app.actions().len(), count);
    let SessionLookup::Active(found) = app.db.find_session(&hash(1), &T, app.now).unwrap() else {
        panic!("the session is gone");
    };
    assert_eq!(found.hold, Hold::Locked);
    let new = new_session(alice, 2);
    assert!(matches!(
        app.db.create_session(&new, &T, app.now),
        Err(DbError::SecondFactorOverdue)
    ));
    let checked = CheckedLogin {
        session: &new,
        verified: "a stored hash",
        rehash: None,
        challenge: &hash(9),
        is_usable: &|_passkey| true,
    };
    let login = |now| app.db.complete_password_login(&checked, &T, now).unwrap();
    for _again in 0..2 {
        assert!(matches!(login(app.now), PasswordLogin::FactorOverdue));
    }
    assert_eq!(app.count(LOGIN_FACTOR_OVERDUE), 1, "at most once a minute");
    // With a factor it is let in, whatever was counted.
    app.add_app(alice);
    assert!(!matches!(login(app.now), PasswordLogin::FactorOverdue));
}

/// The query of a request says the same as the rule of core, whatever stands in the row.
#[test]
fn the_query_is_the_rule() {
    let app = App::new();
    let _root = app.person("root", Role::Admin);
    let alice = app.person("alice", Role::User);
    app.asks(RequiredFor::Everybody, 1);
    let conn = app.db.lock().unwrap();
    let _rows = conn
        .execute(
            "INSERT INTO instance_state (name, value) VALUES ('factor_clock_shows', '100')",
            [],
        )
        .unwrap();
    for used in [0, 1, 9, 10] {
        for counting in [
            Counting::Since(0),
            Counting::Since(89),
            Counting::Since(90),
            Counting::Since(91),
            Counting::Since(100),
            Counting::Since(5_000),
            Counting::StoppedSince(0),
            Counting::StoppedSince(100),
            Counting::Paused,
        ] {
            let (running, stopped) = match counting {
                Counting::Since(from) => (Some(from), None),
                Counting::StoppedSince(from) => (None, Some(from)),
                Counting::Paused => (None, None),
            };
            let _rows = conn
                .execute(
                    "INSERT OR REPLACE INTO factor_times (user_id, length_ms, used_ms, running_from, stopped_from)
                     VALUES (?1, 10, ?2, ?3, ?4)",
                    params![alice, used, running, stopped],
                )
                .unwrap();
            let time = FactorTime {
                length: 10,
                used,
                counting,
            };
            assert_eq!(
                hold_of(&conn, alice).unwrap() == Hold::Locked,
                time.is_over(100),
                "{time:?}"
            );
        }
    }
}

/// A damaged group gives the usual time.
#[test]
fn a_group_that_nobody_can_read_gives_thirty_days() {
    let app = App::new();
    let _alice = app.person("alice", Role::User);
    app.asks(RequiredFor::Everybody, 5);
    let conn = app.db.lock().unwrap();
    assert_eq!(given(&conn).unwrap(), 5 * DAY);
    for broken in [
        "",
        "{}",
        r#"{"required_for":"everybody"}"#,
        r#"{"required_for":"everybody","deadline_days":0}"#,
        r#"{"required_for":"everybody","deadline_days":366}"#,
    ] {
        let _rows = conn
            .execute(
                "UPDATE resources SET body = ?1 WHERE key = 'second-factor'",
                [broken],
            )
            .unwrap();
        assert_eq!(given(&conn).unwrap(), 30 * DAY, "{broken}");
    }
}

/// One reminder for each count, when a week or half of the time is left, and no more once it is sent or the factor is there.
#[test]
fn a_reminder_before_the_end() {
    let mut app = App::new();
    let alice = app.person("alice", Role::User);
    app.asks(RequiredFor::Everybody, 1);
    let _pass = app.pass();
    let _pass = app.run(DAY / 2 - 1);
    let due = |app: &App, round| app.db.due_factor_reminders(round, 10, app.now).unwrap();
    assert_eq!(due(&app, Round::First), Vec::<i64>::new());
    assert_eq!(app.db.begin_factor_reminder(alice, app.now).unwrap(), None);
    let _pass = app.run(1);
    assert_eq!(due(&app, Round::First), [alice]);
    assert_eq!(due(&app, Round::Again), Vec::<i64>::new());
    assert_eq!(
        app.db
            .due_factor_reminders(Round::First, 0, app.now)
            .unwrap(),
        Vec::<i64>::new()
    );
    let first = app
        .db
        .begin_factor_reminder(alice, app.now)
        .unwrap()
        .unwrap();
    assert_eq!((first.user_id, first.failures), (alice, 0));
    assert_eq!(first.until, app.now + DAY / 2);
    // Nobody else makes the same attempt.
    assert_eq!(due(&app, Round::First), Vec::<i64>::new());
    assert_eq!(app.db.begin_factor_reminder(alice, app.now).unwrap(), None);
    let retry_at = app.now + 1;
    app.db
        .finish_factor_reminder(&first, Some(retry_at))
        .unwrap();
    assert!(due(&app, Round::Again).is_empty(), "not yet");
    app.now = retry_at;
    assert_eq!(due(&app, Round::First), Vec::<i64>::new());
    assert_eq!(due(&app, Round::Again), [alice]);
    let second = app
        .db
        .begin_factor_reminder(alice, app.now)
        .unwrap()
        .unwrap();
    assert_eq!(second.failures, 1);
    // What an older attempt says is too late.
    app.db.finish_factor_reminder(&first, None).unwrap();
    app.db
        .finish_factor_reminder(&second, Some(app.now))
        .unwrap();
    assert_eq!(due(&app, Round::Again), [alice]);
    app.add_app(alice);
    assert_eq!(app.db.begin_factor_reminder(alice, app.now).unwrap(), None);
    app.drop_app(alice);
    let third = app
        .db
        .begin_factor_reminder(alice, app.now)
        .unwrap()
        .unwrap();
    app.db.finish_factor_reminder(&third, None).unwrap();
    app.now += HOUR_MS;
    for round in [Round::First, Round::Again] {
        assert!(due(&app, round).is_empty(), "sent");
    }
    // The next count has its own.
    let _released = app.release("alice");
    let _pass = app.pass();
    let _pass = app.run(DAY / 2);
    assert_eq!(due(&app, Round::First), [alice]);
    let _pass = app.run(DAY / 2);
    assert!(due(&app, Round::First).is_empty(), "too late to remind");
}

/// The wait for the next attempt is a time of day. One from a clock that was far ahead is not waited for.
#[test]
fn a_clock_that_was_ahead_does_not_swallow_the_reminder() {
    let mut app = App::new();
    let alice = app.person("alice", Role::User);
    app.asks(RequiredFor::Everybody, 1);
    let _pass = app.pass();
    let _pass = app.run(DAY / 2);
    let right = app.now;
    let next_at = |at: i64| {
        let conn = app.db.lock().unwrap();
        let _rows = conn
            .execute("UPDATE factor_times SET mail_next_at = ?1", [at])
            .unwrap();
    };
    for (at, due) in [
        (right, true),
        (right + 1, false),
        (right + 2 * NOTICE_ATTEMPT_MS, false),
        (right + 2 * NOTICE_ATTEMPT_MS + 1, true),
        (right + 4_000 * DAY, true),
    ] {
        next_at(at);
        let found = app
            .db
            .due_factor_reminders(Round::First, 10, right)
            .unwrap();
        assert_eq!(found == [alice], due, "{}", at - right);
    }
    let begun = |now: i64| app.db.begin_factor_reminder(alice, now).unwrap().is_some();
    assert!(begun(right));
    // Set back during the attempt: by a little it is still under way, by more than an attempt takes it is not waited for.
    assert!(!begun(right - 1));
    assert!(!begun(right - NOTICE_ATTEMPT_MS));
    assert!(begun(right - NOTICE_ATTEMPT_MS - 1));
}

/// What an admin and the account read.
#[test]
fn the_date_that_is_shown() {
    let mut app = App::new();
    let alice = app.person("alice", Role::User);
    let details = |app: &App| {
        let login = Login::parse("alice").unwrap();
        app.db.person(&login).unwrap().unwrap().factor_deadline
    };
    let until = |app: &App| {
        app.db
            .second_factor_status(alice, app.now)
            .unwrap()
            .set_up_until
    };
    assert_eq!((details(&app), until(&app)), (None, None));
    app.asks(RequiredFor::Everybody, 1);
    assert_eq!(until(&app), Some(NOW + DAY));
    let _pass = app.pass();
    let _pass = app.run(HOUR_MS);
    app.now += 30_000;
    // It does not move between two passes.
    assert_eq!(until(&app), Some(NOW + DAY));
    assert_eq!(details(&app).unwrap().until(app.now), NOW + DAY);
    // For somebody no pass has seen yet the time counts from now, not from the last pass.
    let bob = app.person("bob", Role::User);
    let shown = app.db.second_factor_status(bob, app.now).unwrap();
    assert_eq!(shown.set_up_until, Some(app.now + DAY));
    app.add_app(alice);
    assert_eq!(details(&app), None, "it lacks nothing");
    let _pass = app.pass();
    let left = app.left(alice).unwrap();
    app.now += 30_000;
    assert_eq!(
        until(&app),
        Some(app.now + left),
        "what it would have from now on without it"
    );
    app.drop_app(alice);
    let _pass = app.run(DAY);
    let deadline = details(&app).unwrap();
    assert!(deadline.locked);
    assert!(deadline.until(app.now) <= app.now);
}
