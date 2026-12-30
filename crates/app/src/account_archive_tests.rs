//! Tests of the parts of [`crate::account_archive`]; whole archives are in `tests/integration/account_archive.rs`.

use stuffcloud_core::hosting::Visibility;
use stuffcloud_db::SiteUsage;

use super::*;
use crate::hosting::CopyLimits;

fn site(address: &str) -> Site {
    Site {
        id: 1,
        zone: "example.org".to_owned(),
        name: "x".to_owned(),
        address: address.to_owned(),
        chosen: true,
        owner_id: Some(1),
        visibility: Visibility::Internal,
        created_at: 0,
        updated_at: 0,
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
}

#[test]
fn a_folder_is_the_address_unless_windows_would_refuse_it() {
    for (address, folder) in [
        ("garden.example.org", "sites/garden.example.org/draft"),
        // The device CON, whatever comes after the dot.
        ("con.example.org", "sites/_con.example.org/draft"),
        ("com1.example.org", "sites/_com1.example.org/draft"),
    ] {
        let found = folder_of(&site(address), "draft").unwrap();
        assert_eq!(found.as_str(), folder);
    }
    let longest = format!("con.{}", "a".repeat(249));
    assert!(folder_of(&site(&longest), "published").is_some());
}

#[test]
fn only_a_site_that_was_never_published_has_no_published_files() {
    for (state, published) in [
        (SiteState::Draft, false),
        (SiteState::Published, true),
        (SiteState::Expired, true),
        (SiteState::Unpublished, true),
    ] {
        let site = Site {
            state,
            ..site("garden.example.org")
        };
        assert_eq!(is_published(&site), published);
    }
}

#[test]
fn the_entries_have_the_time_of_the_copy() {
    // 2027-01-15 08:00:01 UTC.
    assert_eq!(
        time_of(1_800_000_001_999),
        DosTime::new((2027, 1, 15), (8, 0, 1))
    );
    assert_eq!(time_of(i64::MAX), DosTime::EARLIEST);
}

fn outlet(patience: Patience) -> (Outlet, mpsc::Receiver<Sent>) {
    let (client, receiver) = mpsc::channel(8);
    let outlet = Outlet {
        client,
        patience,
        waited: Duration::ZERO,
        sent: 0,
    };
    (outlet, receiver)
}

#[tokio::test]
async fn what_is_large_goes_out_in_pieces() {
    let (mut outlet, mut client) = outlet(CopyLimits::default().patience());
    let long: Vec<u8> = (0..=250).cycle().take(2 * PIECE_BYTES + 1).collect();
    assert!(outlet.give(Vec::new()).await.is_ok());
    assert!(outlet.give(long.clone()).await.is_ok());
    assert_eq!(outlet.sent, 131_081);
    drop(outlet);
    let mut pieces = Vec::new();
    while let Some(Sent::Data(piece)) = client.recv().await {
        pieces.push(piece);
    }
    let sizes: Vec<usize> = pieces.iter().map(Bytes::len).collect();
    assert_eq!(sizes, [PIECE_BYTES, PIECE_BYTES, 1]);
    assert_eq!(pieces.concat(), long);
}

#[tokio::test]
async fn a_client_that_is_gone_or_too_slow_ends_the_copy() {
    let (mut gone, client) = outlet(CopyLimits::default().patience());
    drop(client);
    assert!(gone.give(vec![1]).await.is_err());
    let (mut slow, _client) = outlet(Patience {
        grace: Duration::ZERO,
        bytes_per_second: 1,
        ..CopyLimits::default().patience()
    });
    slow.waited = Duration::from_secs(3);
    assert!(slow.give(vec![1; 60]).await.is_ok());
    slow.sent = 0;
    assert!(slow.give(vec![1]).await.is_err());
}

/// The server may need as long as it likes for its own work (L5 of the review of #49).
#[tokio::test]
async fn the_time_of_the_server_is_not_that_of_the_client() {
    let patience = Patience {
        grace: Duration::from_millis(100),
        bytes_per_second: u64::MAX,
        ..CopyLimits::default().patience()
    };
    let (mut quick, _client) = outlet(patience);
    for _ in 0..3 {
        tokio::time::sleep(Duration::from_millis(60)).await;
        assert!(quick.give(vec![1]).await.is_ok());
    }
    // The client takes its time instead, always less than it takes to be stalled.
    let (client, mut receiver) = mpsc::channel(1);
    let mut slow = Outlet {
        client,
        patience,
        waited: Duration::ZERO,
        sent: 0,
    };
    let taking = tokio::spawn(async move {
        while let Some(Sent::Data(_piece)) = {
            tokio::time::sleep(Duration::from_millis(60)).await;
            receiver.recv().await
        } {}
    });
    let mut taken = 0;
    while slow.give(vec![1]).await.is_ok() {
        taken += 1;
        assert!(taken < 50, "it is never too slow");
    }
    assert!(slow.waited > patience.grace);
    drop(slow);
    taking.await.unwrap();
}

#[test]
fn the_session_is_looked_at_every_few_megabytes_and_seconds() {
    let (megabytes, seconds) = (4 * 1024 * 1024, Duration::from_secs(5));
    let just_before = Duration::from_millis(4_999);
    for (bytes, elapsed, due) in [
        (0, Duration::ZERO, false),
        (megabytes - 1, just_before, false),
        (megabytes, Duration::ZERO, true),
        (1, seconds, true),
    ] {
        assert_eq!(check_due(bytes, elapsed), due, "{bytes} {elapsed:?}");
    }
}

#[test]
fn a_list_counts_with_its_spare_room_and_the_names() {
    let mut files = Vec::with_capacity(10);
    assert_eq!(list_bytes(&files), 10 * size_of::<FileEntry>());
    for path in ["a.txt", "img/b.png"] {
        files.push(FileEntry {
            path: SafeRelPath::parse(path).unwrap(),
            size: 1,
        });
    }
    assert_eq!(list_bytes(&files), 10 * size_of::<FileEntry>() + 14);
}
