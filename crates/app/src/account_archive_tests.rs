//! Tests of the parts of [`crate::account_archive`]; whole archives are in `tests/integration/account_archive.rs`.

use stuffcloud_core::hosting::Visibility;
use stuffcloud_db::SiteUsage;

use super::*;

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

fn outlet(limits: CopyLimits) -> (Outlet, mpsc::Receiver<Sent>) {
    let (client, receiver) = mpsc::channel(8);
    let outlet = Outlet {
        client,
        limits,
        began: Instant::now(),
        sent: 0,
    };
    (outlet, receiver)
}

#[tokio::test]
async fn what_is_large_goes_out_in_pieces() {
    let (mut outlet, mut client) = outlet(CopyLimits::default());
    let long: Vec<u8> = (0..=250).cycle().take(2 * PIECE_BYTES + 1).collect();
    assert!(outlet.give(Vec::new()).await.is_ok());
    assert!(outlet.give(long.clone()).await.is_ok());
    assert_eq!(outlet.sent, 131_073);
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
    let (mut gone, client) = outlet(CopyLimits::default());
    drop(client);
    assert!(gone.give(vec![1]).await.is_err());
    let (mut slow, _client) = outlet(CopyLimits {
        grace: Duration::ZERO,
        bytes_per_second: 1,
        ..CopyLimits::default()
    });
    slow.began = Instant::now().checked_sub(Duration::from_secs(3)).unwrap();
    assert!(slow.give(vec![1; 60]).await.is_ok());
    slow.sent = 0;
    assert!(slow.give(vec![1]).await.is_err());
}
