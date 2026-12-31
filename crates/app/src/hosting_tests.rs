use std::io;

use stuffcloud_core::archive_settings::{MOST_AT_ONCE, MOST_AT_ONCE_PER_ACCOUNT};
use stuffcloud_core::settings::{DEFAULT_SITE_FILES, MAX_SITE_ENTRIES};
use stuffcloud_core::text_settings::{MOST_FILES, TextSettings};
use stuffcloud_storage::DraftId;

use super::*;
use crate::archive_trial::while_unpacking;

const USAGE: Usage = Usage {
    bytes: 10,
    files: 5,
    folders: 3,
};

#[test]
fn the_limits_of_an_upload_are_the_documented_ones() {
    assert_eq!(
        UploadLimits::default(),
        UploadLimits {
            total: 32,
            per_account: 4,
            idle: Duration::from_secs(30),
            longest: Duration::from_hours(1),
            grace: Duration::from_mins(1),
            bytes_per_second: 8192,
        }
    );
    let limits = UploadLimits::default();
    let minute = Duration::from_mins(1);
    let second = Duration::from_secs(1);
    assert!(!limits.too_slow(minute, 0));
    assert!(limits.too_slow(minute + second, 8191));
    assert!(!limits.too_slow(minute + second, 8192));
}

#[test]
fn a_change_is_what_came_or_went() {
    let after = Usage {
        bytes: 4,
        files: 6,
        folders: 3,
    };
    let forth = difference(Changed {
        before: USAGE,
        after,
    });
    let expected = UsageChange {
        bytes: -6,
        files: 1,
        folders: 0,
    };
    assert_eq!(forth, expected);
    let huge = |before, after| {
        let of = |bytes| Usage { bytes, ..USAGE };
        difference(Changed {
            before: of(before),
            after: of(after),
        })
        .bytes
    };
    assert_eq!(
        (huge(0, u64::MAX), huge(u64::MAX, 0)),
        (i64::MAX, -i64::MAX)
    );
    let counted = noted(USAGE);
    assert_eq!((counted.bytes, counted.files, counted.folders), (10, 5, 3));
}

#[test]
fn the_limits_of_a_site_come_from_the_quotas() {
    let quotas = Quotas {
        site_megabytes: 2,
        site_files: 3,
        site_folders: 4,
        ..Quotas::default()
    };
    let expected = Limits {
        bytes: 2_000_000,
        files: 3,
        folders: 4,
    };
    assert_eq!(site_limits(&quotas), expected);
}

/// What a client reads: never a path of the server, and the limit that was hit.
#[test]
fn every_error_of_the_store_has_an_answer() {
    let limits = Limits {
        bytes: 7,
        files: 8,
        folders: 9,
    };
    let answer = |error: StorageError| {
        let problem = storage_problem(&error, &limits);
        (problem.kind(), problem.body().detail.unwrap())
    };
    for (kind, said) in [
        (LimitKind::Bytes, "7 bytes"),
        (LimitKind::Files, "8 files"),
        (LimitKind::Folders, "9 directories"),
    ] {
        let expected = format!("a site can have {said} at most");
        assert_eq!(
            answer(StorageError::Limit(kind)),
            (ProblemKind::LimitReached, expected)
        );
    }
    let (kind, detail) = answer(StorageError::DraftNotFound);
    assert_eq!(kind, ProblemKind::Conflict);
    assert!(detail.contains("not there any more"), "{detail}");
    let (kind, detail) = answer(StorageError::Collision {
        existing: "A.html".to_owned(),
    });
    assert_eq!(kind, ProblemKind::Conflict);
    assert!(detail.contains("\"A.html\""), "{detail}");
    let (kind, detail) = answer(StorageError::Full);
    assert_eq!(kind, ProblemKind::StorageUnavailable);
    assert!(detail.contains("full"), "{detail}");
    let path = || "/srv/secret".to_owned();
    for error in [
        StorageError::Foreign { path: path() },
        StorageError::Missing { path: path() },
        StorageError::InUse,
        StorageError::Io {
            action: "testing",
            source: io::Error::other(path()),
        },
    ] {
        let (kind, detail) = answer(error);
        assert_eq!(kind, ProblemKind::StorageUnavailable);
        assert!(detail.contains("the reason is in the log"), "{detail}");
        assert!(!detail.contains("secret"), "{detail}");
    }
}

/// The error of the system may have a path in it, so the log gets its kind.
#[test]
fn the_cause_of_a_failure_has_no_path() {
    let error = StorageError::Io {
        action: "testing",
        source: io::Error::new(io::ErrorKind::PermissionDenied, "/srv/secret/diary.html"),
    };
    assert_eq!(cause(&error).as_deref(), Some("permission denied"));
    assert_eq!(cause(&StorageError::Full), None);
}

#[test]
fn a_place_is_given_back() {
    let limits = UploadLimits {
        total: 3,
        per_account: 2,
        ..UploadLimits::default()
    };
    let hosting = Arc::new(Hosting::new(None).with_upload_limits(limits));
    assert_eq!(hosting.upload_limits(), limits);
    let first = hosting.begin_upload(1).unwrap();
    let second = hosting.begin_upload(1).unwrap();
    let own = hosting.begin_upload(1).unwrap_err();
    assert!(
        own.body()
            .detail
            .unwrap()
            .starts_with("2 uploads of this account")
    );
    let third = hosting.begin_upload(2).unwrap();
    let all = hosting.begin_upload(2).unwrap_err();
    assert!(
        all.body()
            .detail
            .unwrap()
            .starts_with("3 uploads are running, and the server takes 3 at once")
    );
    drop(first);
    let fourth = hosting.begin_upload(1).unwrap();
    assert!(hosting.begin_upload(2).is_err());
    drop((second, third, fourth));
    // Nobody is remembered who sends nothing.
    assert_eq!(lock(&hosting.uploading.running).len(), 0);
}

fn text_room(text_kilobytes: u32) -> TextRoom {
    let settings = TextSettings {
        text_kilobytes,
        ..TextSettings::default()
    };
    TextRoom::of(&settings, None)
}

/// #539: a large text takes more of the places, and an account always has room for the largest one.
#[test]
fn a_large_body_takes_more_places() {
    let hosting = Hosting::new(None);
    let (usual, large) = (text_room(2000), text_room(10_000));
    let whole = Shares::of_text(10_000_000);
    let said = |refused: Result<Place, Problem>| refused.unwrap_err().body().detail.unwrap();

    let first = hosting.begin_text_body(1, large, whole).unwrap();
    let own = said(hosting.begin_text_body(1, large, Shares::ONE));
    assert!(
        own.starts_with("1 requests with a text of this account"),
        "{own}"
    );
    let second = hosting.begin_text_body(2, large, whole).unwrap();
    let third = hosting.begin_text_body(3, large, whole).unwrap();
    let all = said(hosting.begin_text_body(4, large, whole));
    assert!(all.starts_with("as many requests with a text"), "{all}");
    let small = || hosting.begin_text_body(4, large, Shares::ONE);
    let fourth = (small().unwrap(), small().unwrap());
    assert!(hosting.begin_text_body(5, large, Shares::ONE).is_err());

    // The admin allows less. Those that run keep what they have, and until enough of them are done nobody gets a place.
    drop((first, fourth));
    assert!(hosting.begin_text_body(5, usual, Shares::ONE).is_err());
    drop(second);
    let mut now: Vec<Place> = [4, 4, 5]
        .map(|user| hosting.begin_text_body(user, usual, Shares::ONE).unwrap())
        .into();
    assert!(hosting.begin_text_body(5, usual, Shares::ONE).is_err());
    drop(third);
    now.push(hosting.begin_text_body(5, usual, Shares::ONE).unwrap());
    assert!(hosting.begin_text_body(5, usual, Shares::ONE).is_err());
    drop(now);
    assert_eq!(lock(&hosting.text_bodies.running).len(), 0);
}

/// However many lines they come from, clients without an account have the places of one account, and what one of them does is not held against the next.
#[test]
fn all_strangers_send_texts_in_the_places_of_one_account() {
    let hosting = Hosting::new(None);
    let room = text_room(2000);
    let line = |number: i64| hosting.begin_text_body(Holder::Stranger(number), room, Shares::ONE);
    let two = (line(1).unwrap(), line(2).unwrap());
    let said = line(3).unwrap_err().body().detail.unwrap();
    assert_eq!(
        said,
        "2 requests with a text of clients without an account are running, and no more can at once; try again in 5 seconds"
    );
    assert!(hosting.begin_text_body(1, room, Shares::ONE).is_ok());
    assert!(
        hosting
            .begin_text_body(Holder::Links(1), room, Shares::ONE)
            .is_ok()
    );
    drop(two);
    let mut sending = hosting.begin_sending(Holder::Stranger(1), room, Shares::ONE);
    sending.since = sending.since.checked_sub(Duration::from_mins(10)).unwrap();
    drop(sending);
    assert!(line(1).is_err());
    assert!(line(2).is_ok());
}

/// The finding: four accounts that send their texts as slowly as they may kept everybody else from sending one.
#[test]
fn whoever_is_long_at_sending_texts_has_to_pause() {
    let second = Duration::from_secs(1);
    let hosting = Hosting::new(None);
    let (usual, large) = (text_room(2000), text_room(10_000));
    // All of it at one moment, so the limit is exact however slow the machine is.
    let now = Instant::now();
    let send = |user: i64, room, shares, time| {
        let mut sending = hosting.begin_sending(user, room, shares);
        sending.since = now.checked_sub(time).unwrap();
        sending.count(now);
        // It is counted. That dropping it counts too is a test of its own.
        sending.time = Arc::new(HeldTime::new(TEXT_BODY_REGAIN, TEXT_BODY_PAUSE));
        drop(sending);
        hosting.text_sending.pause(user, now)
    };
    let begin = |user: i64, room| hosting.begin_text_body_at(user.into(), room, Shares::ONE, now);
    // Four as slow as they may be are free for an account that was quiet.
    for _ in 0..4 {
        assert_eq!(send(1, usual, Shares::ONE, 30 * second), Duration::ZERO);
    }
    assert!(begin(1, usual).is_ok());
    // And nothing beyond them.
    let more = Duration::from_nanos(1);
    assert_eq!(send(1, usual, Shares::ONE, more), TEXT_BODY_REGAIN * more);
    assert!(begin(1, usual).is_err());
    let pause = send(1, usual, Shares::ONE, 30 * second);
    assert_eq!(pause, TEXT_BODY_REGAIN * (30 * second + more));
    let refused = begin(1, usual).unwrap_err().body().detail.unwrap();
    assert!(
        refused.contains("this account sent texts too slowly"),
        "{refused}"
    );
    assert!(begin(2, usual).is_ok());

    // 10 MB at 1 Mbit/s are 80 seconds, for five shares, and that is free too.
    let whole = Shares::of_text(10_000_000);
    assert_eq!(send(3, large, whole, 80 * second), Duration::ZERO);
    let _two = [1, 2].map(|_| send(4, large, Shares::ONE, 300 * second));
    assert!(begin(4, large).is_ok());
    assert_eq!(send(3, large, whole, 150 * second), TEXT_BODY_PAUSE);
    // Minutes are left of it, so the real time that this looks at is far from the end.
    hosting.sweep_paces(0, 0);
    assert!(hosting.text_sending.counted(3, now).is_some());
}

/// The body counts when it is there or given up, with the real time. It is minutes over the limit, so no slow machine changes anything.
#[test]
fn the_time_of_a_body_counts_when_it_ends() {
    let hosting = Hosting::new(None);
    let room = text_room(2000);
    let mut sending = hosting.begin_sending(1, room, Shares::ONE);
    let now = sending.since;
    sending.since = now.checked_sub(Duration::from_mins(10)).unwrap();
    assert!(hosting.begin_text_body(1, room, Shares::ONE).is_ok());
    drop(sending);
    assert_eq!(hosting.text_sending.pause(1, now), TEXT_BODY_PAUSE);
    assert!(hosting.begin_text_body(1, room, Shares::ONE).is_err());
}

#[tokio::test]
async fn a_large_rendering_leaves_no_room_for_another() {
    let hosting = Hosting::new(None);
    let (usual, large) = (text_room(2000), text_room(10_000));
    let whole = Shares::of_text(10_000_000);
    // Two at once with the defaults.
    let first = hosting.begin_rendering(usual, Shares::ONE).await.unwrap();
    let second = hosting.try_rendering(usual, Shares::ONE).unwrap();
    assert!(hosting.try_rendering(usual, Shares::ONE).is_none());
    // The setting goes up while they run: a large one has all of the memory to itself, so it waits for both.
    drop(first);
    assert!(hosting.try_rendering(large, whole).is_none());
    drop(second);
    let alone = hosting.try_rendering(large, whole).unwrap();
    assert!(hosting.try_rendering(large, Shares::ONE).is_none());
    drop(alone);
    // Or five small ones.
    let small: Vec<_> = (0..5)
        .map(|_| hosting.try_rendering(large, Shares::ONE).unwrap())
        .collect();
    assert!(hosting.try_rendering(large, Shares::ONE).is_none());
    drop(small);
}

/// #52: one for an account at first, so nobody keeps the threads busy alone.
#[test]
fn archives_have_places_of_their_own() {
    let settings = ArchiveSettings::default();
    let hosting = Hosting::new(None);
    let mut all: Vec<Place> = (1..=8)
        .map(|user| hosting.begin_archive(user, &settings).unwrap())
        .collect();
    let said = |refused: Result<Place, Problem>| refused.unwrap_err().body().detail.unwrap();
    let full = said(hosting.begin_archive(9, &settings));
    assert!(full.starts_with("8 archives are running, and the server takes 8 at once"));
    drop(all.pop());
    let own = said(hosting.begin_archive(1, &settings));
    assert!(own.starts_with("1 archives of this account are running, and 1 can at once"));
    assert!(hosting.begin_archive(9, &settings).is_ok());
    // Uploads of single files go on.
    assert!(hosting.begin_upload(1).is_ok());
}

/// #52: the numbers are those of the moment. After lower ones nobody loses a place, and nobody gets one before there are few enough.
#[test]
fn places_for_archives_follow_the_settings() {
    let hosting = Hosting::new(None);
    let of = |at_once, at_once_per_account| ArchiveSettings {
        at_once,
        at_once_per_account,
        ..ArchiveSettings::default()
    };
    let mut own: Vec<Place> = (0..3)
        .map(|_| hosting.begin_archive(1, &of(3, 3)).unwrap())
        .collect();
    assert!(hosting.begin_archive(2, &of(3, 3)).is_err());
    let other = hosting.begin_archive(2, &of(4, 3)).unwrap();
    // Four run, and two are allowed from now on.
    for left in [3, 2, 1] {
        assert!(hosting.begin_archive(3, &of(2, 1)).is_err(), "{left}");
        assert!(hosting.begin_archive(1, &of(2, 1)).is_err(), "{left}");
        drop(own.pop());
    }
    assert!(hosting.begin_archive(2, &of(2, 1)).is_err());
    let _third = hosting.begin_archive(3, &of(2, 1)).unwrap();
    drop(other);
    let _again = hosting.begin_archive(2, &of(2, 1)).unwrap();
}

/// All archives share a memory, those of one account have a part of it at most, and each gives back what it had.
#[test]
fn archives_share_a_memory() {
    let hosting = Hosting::new(None).with_archive_memory(10, 8);
    let [mut one, mut second, mut other] =
        [1, 1, 2].map(|user_id| hosting.begin_archive_memory(user_id));
    let hold = |memory: &mut ArchiveMemory, bytes| {
        hosting
            .hold_archive_memory(memory, bytes)
            .map_err(|problem| {
                assert_eq!(problem.kind(), ProblemKind::TooManyRequests);
                problem.body().detail.unwrap()
            })
    };
    let kept = || {
        lock(&hosting.archive_memory)
            .iter()
            .map(|(user_id, bytes)| (*user_id, *bytes))
            .collect::<Vec<_>>()
    };
    let own = "the archives of this account that are being unpacked";
    let all = "the archives that are being unpacked";

    hold(&mut one, 4).unwrap();
    hold(&mut one, 5).unwrap();
    // Less is no reason to give anything back before the end.
    hold(&mut one, 3).unwrap();
    hold(&mut one, 5).unwrap();
    assert_eq!(kept(), [(1, 5)]);
    // Both archives of the account count together.
    assert!(hold(&mut second, 4).unwrap_err().starts_with(own));
    assert!(hold(&mut one, usize::MAX).unwrap_err().starts_with(own));
    assert_eq!(kept(), [(1, 5)]);
    hold(&mut second, 3).unwrap();
    assert_eq!(kept(), [(1, 8)]);
    // And those of all accounts.
    assert!(hold(&mut other, 3).unwrap_err().starts_with(all));
    hold(&mut other, 2).unwrap();
    assert_eq!(kept(), [(1, 8), (2, 2)]);
    drop(one);
    assert_eq!(kept(), [(1, 3), (2, 2)]);
    hold(&mut other, 7).unwrap();
    drop(second);
    assert_eq!(kept(), [(2, 7)]);
    drop(other);
    assert_eq!(kept(), []);
}

/// The bounds of the settings are chosen from the places of uploads: each archive is one of them.
#[test]
fn archives_never_take_all_places_of_uploads() {
    let uploads = UploadLimits::default();
    assert_eq!(usize::try_from(MOST_AT_ONCE).unwrap() * 2, uploads.total);
    assert_eq!(
        usize::try_from(MOST_AT_ONCE_PER_ACCOUNT).unwrap(),
        uploads.per_account
    );
}

/// Review of #500: with those of the uploads they leave most of the 512 threads of the pool to the database.
#[test]
fn other_calls_of_the_store_have_places_of_their_own() {
    let hosting = Hosting::new(None);
    let uploads: Vec<Place> = (0..4).map(|_| hosting.begin_upload(1).unwrap()).collect();
    let mut calls = Vec::new();
    for user in 1..=4 {
        calls.extend((0..4).map(|_| hosting.begin_call(user).unwrap()));
    }
    let said = |refused: Result<Place, Problem>| refused.unwrap_err().body().detail.unwrap();
    let own = said(hosting.begin_call(1));
    assert!(own.starts_with("4 requests for files of this account"));
    let all = said(hosting.begin_call(5));
    assert!(all.starts_with("16 requests for files are running, and the server takes 16 at once"));
    drop(uploads);
    assert!(hosting.begin_call(5).is_err());
    drop(calls.pop());
    assert!(hosting.begin_call(5).is_ok());
}

#[test]
fn copies_have_places_and_a_least_speed() {
    let hosting = Hosting::new(None);
    let limits = hosting.copy_limits();
    assert_eq!(
        limits,
        CopyLimits {
            total: 16,
            per_account: 1,
            stalled: Duration::from_secs(30),
            grace: Duration::from_mins(5),
            bytes_per_second: 65_536,
            directory_bytes: 33_554_432,
            memory_bytes: 134_217_728,
            pause: Duration::from_millis(250),
        }
    );
    let first = hosting.begin_copy(1).unwrap();
    assert!(hosting.begin_copy(1).is_err());
    let others: Vec<Place> = (2..=16).map(|id| hosting.begin_copy(id).unwrap()).collect();
    let refused = hosting.begin_copy(17).unwrap_err().body().detail.unwrap();
    assert!(
        refused.starts_with("16 copies with files are running, and the server takes 16 at once")
    );
    // Neither uploads nor other calls count.
    assert!(hosting.begin_upload(1).is_ok() && hosting.begin_call(1).is_ok());
    drop(first);
    assert!(hosting.begin_copy(17).is_ok());
    drop(others);

    let grace = Duration::from_mins(5);
    let second = Duration::from_secs(1);
    for (elapsed, bytes, slow) in [
        (Duration::ZERO, 0, false),
        (grace, 0, false),
        (grace + second, 0, true),
        (grace + second, 65_535, true),
        (grace + second, 65_536, false),
        (grace + second * 10, 65_536 * 10, false),
        (grace + second * 11, 65_536 * 10, true),
        (Duration::MAX, u64::MAX, true),
    ] {
        assert_eq!(
            limits.patience().too_slow(elapsed, bytes),
            slow,
            "{elapsed:?} {bytes}"
        );
    }
    // One memory for all, given back with the copy.
    let all = limits.memory_bytes;
    let most = hosting.copy_memory(all - 1).unwrap();
    assert!(hosting.copy_memory(2).is_none());
    let last = hosting.copy_memory(1).unwrap();
    assert!(hosting.copy_memory(0).is_some());
    assert!(hosting.copy_memory(1).is_none() && hosting.copy_memory(usize::MAX).is_none());
    drop(last);
    assert!(hosting.copy_memory(2).is_none() && hosting.copy_memory(1).is_some());
    drop(most);
    assert!(hosting.copy_memory(all).is_some());

    let without = CopyLimits {
        bytes_per_second: 0,
        ..limits
    };
    assert!(!without.patience().too_slow(Duration::MAX, 0));
}

#[test]
fn a_site_is_published_by_one_task() {
    let hosting = Arc::new(Hosting::new(None));
    let place = hosting.begin_publish(1).unwrap();
    assert!(hosting.begin_publish(1).is_none());
    assert!(hosting.begin_publish(2).is_some());
    drop(place);
    assert!(hosting.begin_publish(1).is_some());
}

#[tokio::test]
async fn hosting_is_off_or_waits_for_its_directory_or_works() {
    let off = Hosting::default();
    assert_eq!((off.is_configured(), off.to_open()), (false, None));
    let refused = |hosting: &Hosting| hosting.files().map(|_files| ()).unwrap_err().kind();
    assert_eq!(refused(&off), ProblemKind::HostingNotConfigured);

    let dir = tempfile::tempdir().unwrap();
    let hosting = Hosting::new(Some(dir.path().to_owned()));
    assert_eq!(
        (hosting.is_configured(), hosting.to_open()),
        (true, Some(dir.path().to_owned()))
    );
    assert_eq!(refused(&hosting), ProblemKind::StorageUnavailable);
    assert!(hosting.opened().is_none());
    let store = Store::open(dir.path().to_owned()).await.unwrap();
    assert_eq!(
        (store.unsettled(), format!("{store:?}")),
        (Vec::new(), "Store".to_owned())
    );
    assert!(hosting.put_store(store));
    assert_eq!(hosting.to_open(), None);
    let draft = DraftId::from_bytes([1; 16]);
    hosting.files().unwrap().create(&draft).await.unwrap();
    let drafts = hosting.opened().unwrap().files().drafts().await.unwrap();
    assert_eq!(drafts, [draft]);
    // The one that is in use stays.
    let other = tempfile::tempdir().unwrap();
    assert!(!hosting.put_store(Store::open(other.path().to_owned()).await.unwrap()));
    assert_eq!(hosting.files().unwrap().drafts().await.unwrap().len(), 1);
}

#[test]
fn who_made_no_site_for_a_while_is_forgotten() {
    let hosting = Hosting::default();
    for _ in 0..20 {
        hosting.admit_creation(1, 1000).unwrap();
    }
    let refused = hosting.admit_creation(1, 1000).unwrap_err();
    assert_eq!(refused.kind(), ProblemKind::TooManyRequests);
    assert_eq!(hosting.creations.len(), 1);
    hosting.sweep_paces(1000 + 20 * 60_000 - 1, 1000 + 20 * 60_000 - 1);
    assert_eq!(hosting.creations.len(), 1);
    hosting.sweep_paces(1000 + 20 * 60_000, 1000 + 20 * 60_000);
    assert_eq!(hosting.creations.len(), 0);
    // The same for the other paces.
    hosting.admit_write(1, 1000).unwrap();
    hosting.admit_file(1, 1000).unwrap();
    hosting.sweep_paces(1000 + 100 - 1, 1000 + 100 - 1);
    assert_eq!((hosting.writes.len(), hosting.file_writes.len()), (1, 1));
    hosting.sweep_paces(1000 + 100, 1000 + 100);
    assert_eq!((hosting.writes.len(), hosting.file_writes.len()), (1, 0));
    hosting.sweep_paces(1000 + 30_000 - 1, 1000 + 30_000 - 1);
    assert_eq!(hosting.writes.len(), 1);
    hosting.sweep_paces(1000 + 30_000, 1000 + 30_000);
    assert_eq!(hosting.writes.len(), 0);
}

/// #503: files have a pace of their own, so however many there are, a change of a site only waits for other changes.
#[test]
fn files_take_nothing_from_the_changes_of_an_account() {
    let now = 1000;
    let hosting = Hosting::default();
    let site = |now| hosting.admit_write(1, now);
    let file = |now| hosting.admit_file(1, now);
    for _ in 0..90_000 {
        file(now).unwrap();
    }
    let refused = file(now).unwrap_err();
    assert_eq!(refused.kind(), ProblemKind::TooManyRequests);
    let said = refused.body().detail.unwrap();
    assert!(said.contains("too many files"), "{said}");
    for _ in 0..300 {
        site(now).unwrap();
    }
    let refused = site(now).unwrap_err();
    assert_eq!(refused.kind(), ProblemKind::TooManyRequests);
    let said = refused.body().detail.unwrap();
    assert!(said.contains("too many changes to its sites"), "{said}");
    assert!(said.contains("30 seconds"), "{said}");
    assert!(file(now + 99).is_err());
    // A file whenever there can be one again: the next change comes in time all the same.
    for tenth in 1..=300 {
        file(now + tenth * 100).unwrap();
        assert!(tenth == 300 || site(now + tenth * 100).is_err());
    }
    site(now + 30_000).unwrap();
    // Somebody else has a budget of their own.
    hosting.admit_write(2, now).unwrap();
    hosting.admit_file(2, now).unwrap();
}

/// #544: with the numbers of every instance: which archives begin, and how long the next one waits.
#[test]
fn an_archive_begins_when_a_file_could_be_sent() {
    let now = 1000;
    let wait = |hosting: &Hosting, now| {
        let refused = hosting.check_archive(1, now).unwrap_err();
        assert_eq!(refused.kind(), ProblemKind::TooManyRequests);
        let said = refused.body().detail.unwrap();
        assert!(
            said.contains("Nothing of this archive was unpacked"),
            "{said}"
        );
        refused.retry_after().unwrap()
    };
    // Eighteen of the largest default sites one after the other, without a wait. The next needs its first file to be made up for.
    let hosting = Hosting::default();
    for _ in 0..18 {
        hosting.check_archive(1, now).unwrap();
        hosting.count_entries(1, now, u64::from(DEFAULT_SITE_FILES));
    }
    assert_eq!(wait(&hosting, now), 1);
    hosting.check_archive(1, now + 100).unwrap();
    hosting.count_entries(1, now + 100, u64::from(DEFAULT_SITE_FILES));
    assert_eq!(wait(&hosting, now + 100), 500);
    // Somebody else has a pace of their own.
    hosting.check_archive(2, now).unwrap();

    // The largest site there can be goes through when the account has one file left.
    let hosting = Hosting::default();
    for _ in 0..89_999 {
        hosting.admit_file(1, now).unwrap();
    }
    hosting.check_archive(1, now).unwrap();
    let largest = u64::from(MAX_SITE_ENTRIES);
    hosting.count_entries(1, now, largest);
    hosting.count_entries(1, now, largest);
    // 199 999 are beyond the burst, and one more is the next file.
    assert_eq!(wait(&hosting, now), 20_000);
    let refused = hosting.admit_file(1, now).unwrap_err();
    assert_eq!(refused.retry_after(), Some(20_000));
    assert_eq!(wait(&hosting, now + 19_999_999), 1);
    hosting.check_archive(1, now + 20_000_000).unwrap();
}

/// The overdraft is what one account can take beyond the burst, so none of it is forgotten: its archives at once, with the folder around each,
/// and the texts that the pace of changes lets through at once.
#[test]
fn the_overdraft_holds_all_that_never_waits() {
    let archives = i64::from(MOST_AT_ONCE_PER_ACCOUNT) * (2 * i64::from(MAX_SITE_ENTRIES) + 1);
    let largest = while_unpacking(Limits {
        bytes: 1,
        files: u64::from(MAX_SITE_ENTRIES),
        folders: u64::from(MAX_SITE_ENTRIES),
    });
    assert_eq!(largest.files + largest.folders, 200_001);
    // Its files, the page, and the directory of the files.
    let text = i64::from(MOST_FILES) + 2;
    let entries = archives + WRITE_PACE.burst * text;
    assert_eq!(FILE_PACE.overdraft, entries);
    // While something is made up for, texts take less than is given back, so they never add to it for long.
    assert!(text * FILE_PACE.interval_ms < WRITE_PACE.interval_ms);

    let hosting = Hosting::default();
    for _ in 0..90_000 {
        hosting.admit_file(1, 0).unwrap();
    }
    hosting.count_entries(1, 0, u64::try_from(entries - 1).unwrap());
    let wait = |hosting: &Hosting| hosting.admit_file(1, 0).unwrap_err().retry_after();
    assert_eq!(wait(&hosting), Some(86_061));
    assert_eq!(hosting.file_writes.check(1, 0), Err(86_060_400));
    hosting.count_entries(1, 0, 1);
    assert_eq!(hosting.file_writes.check(1, 0), Err(86_060_500));
    hosting.count_entries(1, 0, u64::MAX);
    assert_eq!(hosting.file_writes.check(1, 0), Err(86_060_500));
}

/// What comes through edit links counts for nobody, because their pace of changes keeps it below the pace of files.
#[test]
fn what_edit_links_can_write_stays_below_the_pace_of_files() {
    let text = i64::from(MOST_FILES) + 2;
    assert_eq!(WRITE_PACE.burst * text, 60_600);
    assert!(WRITE_PACE.burst * text < FILE_PACE.burst);
    assert!(text * FILE_PACE.interval_ms < WRITE_PACE.interval_ms);
}

const NOTHING: Needed = Needed {
    bytes: 0,
    entries: 0,
};

/// #503: the reserve stays, in bytes and in files, and what the disk does not say stops nobody.
#[test]
fn uploads_leave_the_reserve_alone() {
    let free = |bytes, entries| Free { bytes, entries };
    let needed = Needed {
        bytes: 30,
        entries: 2,
    };
    let reserve = 4 * 16_384;
    for (bytes, entries, enough) in [
        (reserve + 30, 6, true),
        (reserve + 29, 6, false),
        (reserve + 30, 5, false),
    ] {
        let both = free(Some(bytes), Some(entries));
        assert_eq!(leaves_reserve(&both, reserve, needed), enough);
    }
    assert!(leaves_reserve(&free(None, Some(6)), reserve, needed));
    assert!(leaves_reserve(
        &free(Some(reserve + 30), None),
        reserve,
        needed
    ));
    assert!(!leaves_reserve(
        &free(Some(u64::MAX - 1), None),
        u64::MAX,
        NOTHING
    ));
}

#[tokio::test]
async fn uploads_that_run_need_room_until_they_end() {
    let hosting = Hosting::default().with_reserve(0);
    let needs = |bytes, folders| SiteUsage {
        bytes,
        files: 1,
        folders,
    };
    // Without a reserve nobody asks the disk, so there need not be a store.
    let first = hosting.begin_room(needs(10, 0)).await.unwrap();
    let second = hosting.begin_room(needs(5, 2)).await.unwrap();
    let all = Needed {
        bytes: 15 + 4 * 4096,
        entries: 4,
    };
    assert_eq!(*lock(&hosting.needed), all);
    drop(first);
    let one = Needed {
        bytes: 5 + 3 * 4096,
        entries: 3,
    };
    assert_eq!(*lock(&hosting.needed), one);
    drop(second);
    assert_eq!(*lock(&hosting.needed), NOTHING);
    // With one it does, and a request that is refused needs nothing any more.
    let hosting = hosting.with_reserve(1);
    let refused = hosting.begin_room(needs(10, 0)).await.unwrap_err();
    assert_eq!(refused.kind(), ProblemKind::HostingNotConfigured);
    assert_eq!(*lock(&hosting.needed), NOTHING);
}

/// #503: what a client can cause hid a broken disk for a minute.
#[test]
fn an_error_that_happens_often_hides_no_other() {
    #[derive(Clone, Default)]
    struct Log(Arc<Mutex<Vec<u8>>>);
    impl io::Write for Log {
        fn write(&mut self, data: &[u8]) -> io::Result<usize> {
            lock(&self.0).extend_from_slice(data);
            Ok(data.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    let log = Log::default();
    let writer = log.clone();
    let capture = tracing_subscriber::fmt()
        .with_max_level(tracing::Level::DEBUG)
        .with_ansi(false)
        .with_writer(move || writer.clone())
        .finish();
    let hosting = Hosting::default();
    let disk = || StorageError::Io {
        action: "testing",
        source: io::Error::other("no"),
    };
    tracing::subscriber::with_default(capture, || {
        for _ in 0..3 {
            hosting.note_failure("listing", &StorageError::DraftNotFound);
            hosting.note_failure("listing", &StorageError::Full);
            hosting.note_failure("listing", &disk());
            hosting.note_failure("storing", &disk());
        }
    });
    let log = String::from_utf8(lock(&log.0).clone()).unwrap();
    let count = |level: &str| log.lines().filter(|line| line.contains(level)).count();
    assert_eq!(
        (count("ERROR"), count("DEBUG"), log.lines().count()),
        (3, 1, 4),
        "{log}"
    );
}

#[test]
fn only_what_a_client_can_cause_is_no_failure() {
    let path = String::new;
    for (error, by_client) in [
        (StorageError::DraftNotFound, true),
        (StorageError::SiteNotFound, true),
        (StorageError::FileNotFound, true),
        (StorageError::Collision { existing: path() }, true),
        (StorageError::Limit(LimitKind::Files), true),
        (StorageError::Source(io::Error::other("cut")), true),
        (StorageError::DraftExists, false),
        (StorageError::Full, false),
        (StorageError::Foreign { path: path() }, false),
        (StorageError::Missing { path: path() }, false),
        (StorageError::InUse, false),
    ] {
        assert_eq!(sort(&error).1, by_client, "{error:?}");
    }
}

/// #503: each kind of error has a line of its own in the log, and only what a client causes is no error there.
#[test]
fn every_kind_of_error_has_its_own_sort() {
    let path = || "example.org/garden".to_owned();
    let broken = || io::Error::other("broken");
    let of_the_operator = [
        (StorageError::DraftExists, "draft exists"),
        (StorageError::Full, "full"),
        (StorageError::Foreign { path: path() }, "foreign"),
        (StorageError::Missing { path: path() }, "missing"),
        (StorageError::InUse, "in use"),
        (
            StorageError::Io {
                action: "testing",
                source: broken(),
            },
            "io",
        ),
    ];
    for (error, name) in of_the_operator {
        assert_eq!(sort(&error), (name, false));
    }
    let of_a_client = [
        (StorageError::DraftNotFound, "no draft"),
        (StorageError::SiteNotFound, "no site"),
        (StorageError::FileNotFound, "no file"),
        (StorageError::Limit(LimitKind::Files), "limit"),
        (StorageError::Source(broken()), "source"),
    ];
    for (error, name) in of_a_client {
        assert_eq!(sort(&error), (name, true));
    }
}

impl Places {
    /// How many are taken.
    pub(crate) fn in_use(&self) -> usize {
        lock(&self.running).values().map(|taken| taken.shares).sum()
    }
}
