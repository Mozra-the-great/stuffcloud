use std::io;

use stuffcloud_storage::DraftId;

use super::*;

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
        }
    );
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
    assert!(all.body().detail.unwrap().starts_with("as many uploads"));
    drop(first);
    let fourth = hosting.begin_upload(1).unwrap();
    assert!(hosting.begin_upload(2).is_err());
    drop((second, third, fourth));
    // Nobody is remembered who sends nothing.
    assert_eq!(lock(&hosting.uploading.running).len(), 0);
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
    assert!(
        own.starts_with("4 requests for files of this account"),
        "{own}"
    );
    let all = said(hosting.begin_call(5));
    assert!(all.starts_with("as many requests for files"), "{all}");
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
        refused.starts_with("as many copies with files"),
        "{refused}"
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
        assert_eq!(limits.too_slow(elapsed, bytes), slow, "{elapsed:?} {bytes}");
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
    assert!(!without.too_slow(Duration::MAX, 0));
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
    hosting.sweep_creations(1000 + 20 * 60_000 - 1);
    assert_eq!(hosting.creations.len(), 1);
    hosting.sweep_creations(1000 + 20 * 60_000);
    assert_eq!(hosting.creations.len(), 0);
}
