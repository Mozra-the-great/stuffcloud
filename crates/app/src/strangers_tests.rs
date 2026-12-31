//! Tests of [`crate::strangers`]. Where a client has to be is tested in `stuffcloud_core::client_ip`, and through the app in
//! `tests/integration/anonymous_sites.rs`.

use std::sync::Arc;

use axum::http::StatusCode;

use super::*;

const NOW: i64 = 1_800_000_000_000;

fn ip(text: &str) -> IpAddr {
    text.parse().unwrap()
}

/// How many of `clients` in turn are admitted before the first refusal, and how long that one has to wait.
fn admitted(
    paces: &Paces,
    strangers: &Strangers,
    now: i64,
    client: impl Fn(i64) -> String,
) -> (i64, i64) {
    for number in 0..100_000 {
        if let Err(wait) = paces.admit(strangers.of(ip(&client(number))), now) {
            return (number, wait);
        }
    }
    panic!("nobody was refused");
}

/// The numbers of ADR 0083, by one line and by one network, and how long the first one waits that is refused.
#[test]
fn a_line_and_a_network_have_their_paces() {
    let one = |_| "192.168.1.20".to_owned();
    let many = |number: i64| format!("192.168.{}.{}", number / 250, number % 250 + 1);
    for (rules, line, network) in [
        (STRANGER_CREATIONS, (5, 600_000), (30, 60_000)),
        (STRANGER_WRITES, (60, 30_000), (300, 5_000)),
        (STRANGER_FILES, (1_000, 1_000), (10_000, 100)),
    ] {
        let strangers = Strangers::default();
        let paces = Paces::new(rules);
        assert_eq!(admitted(&paces, &strangers, NOW, one), line);
        // What was refused did not count: after the wait there is room for exactly one more.
        let stranger = strangers.of(ip("192.168.1.20"));
        assert_eq!(paces.admit(stranger, NOW + line.1 - 1), Err(1));
        assert_eq!(paces.admit(stranger, NOW + line.1), Ok(()));
        assert_eq!(paces.admit(stranger, NOW + line.1), Err(line.1));
        // The lines of one IPv6 network.
        let paces = Paces::new(rules);
        let lines = |number: i64| format!("fd00:1:2:{:x}00::1", number % 256);
        assert_eq!(admitted(&paces, &strangers, NOW, lines), network);
        let elsewhere = strangers.of(ip("fd00:1:3:1::1"));
        assert_eq!(paces.admit(elsewhere, NOW), Ok(()));
        // An address of IPv4 is a line, and its neighbours are its network.
        let paces = Paces::new(rules);
        let (count, _wait) = admitted(&paces, &strangers, NOW, many);
        assert!(count >= network.0, "{count}");
    }
}

/// A network that is busy does not use up the pace of a line in it, and a line that is refused none of its network.
#[test]
fn a_refusal_counts_for_nobody() {
    let strangers = Strangers::default();
    let paces = Paces::new([pace(1_000, 2), pace(1_000, 3)]);
    let [one, two, three] = ["fd00:1:2:100::1", "fd00:1:2:200::1", "fd00:1:2:300::1"]
        .map(|address| strangers.of(ip(address)));
    assert_eq!(paces.admit(one, NOW), Ok(()));
    assert_eq!(paces.admit(one, NOW), Ok(()));
    assert_eq!(paces.admit(one, NOW), Err(1_000));
    assert_eq!(paces.admit(two, NOW), Ok(()));
    assert_eq!(paces.admit(three, NOW), Err(1_000));
    // Its line is as fresh as before: two at once, as soon as the network has them.
    assert_eq!(paces.admit(three, NOW + 3_000), Ok(()));
    assert_eq!(paces.admit(three, NOW + 3_000), Ok(()));
    assert_eq!(paces.admit(three, NOW + 3_000), Err(1_000));
}

#[test]
fn directories_count_like_files() {
    let strangers = Strangers::default();
    let stranger = strangers.of(ip("192.168.1.20"));
    strangers.count_entries(stranger, 0, 999);
    assert!(strangers.admit_file(stranger, 0).is_ok());
    let refused = strangers.admit_file(stranger, 0).unwrap_err();
    assert_eq!(refused.kind(), ProblemKind::TooManyRequests);
    // For the network too.
    let neighbour = strangers.of(ip("192.168.1.21"));
    strangers.count_entries(neighbour, 0, u64::MAX);
    let third = strangers.of(ip("192.168.1.22"));
    assert!(strangers.admit_file(third, 0).is_err());
}

/// Each kind has a pace of its own, and says what it is about.
#[test]
fn the_paces_do_not_share() {
    let strangers = Strangers::default();
    let stranger = strangers.of(ip("192.168.1.20"));
    let texts = [
        (0..6)
            .map(|_| strangers.admit_creation(stranger, NOW))
            .collect::<Vec<_>>(),
        (0..61)
            .map(|_| strangers.admit_write(stranger, NOW))
            .collect(),
        (0..1001)
            .map(|_| strangers.admit_file(stranger, NOW))
            .collect(),
    ]
    .map(|mut all| {
        let last = all.pop().unwrap().unwrap_err();
        assert!(all.iter().all(Result::is_ok));
        format!("{last:?}")
    });
    assert!(
        texts[0].contains("too many sites were made without an account from your network"),
        "{}",
        texts[0]
    );
    assert!(
        texts[1].contains("too many changes to sites without an account came from your network"),
        "{}",
        texts[1]
    );
    assert!(
        texts[2].contains("too many files for sites without an account were sent"),
        "{}",
        texts[2]
    );
}

#[test]
fn whoever_did_nothing_for_a_while_is_forgotten() {
    let strangers = Strangers::default();
    let stranger = strangers.of(ip("192.168.1.20"));
    let known = |strangers: &Strangers| {
        [&strangers.creations, &strangers.writes, &strangers.files]
            .map(|paces| (paces.lines.len(), paces.networks.len()))
    };
    strangers.admit_creation(stranger, NOW).unwrap();
    strangers.admit_write(stranger, NOW).unwrap();
    strangers.admit_file(stranger, 5).unwrap();
    assert_eq!(known(&strangers), [(1, 1); 3]);
    strangers.sweep(NOW, 5);
    assert_eq!(known(&strangers), [(1, 1); 3]);
    strangers.sweep(NOW + 600_000, 5);
    assert_eq!(known(&strangers), [(0, 0), (0, 0), (1, 1)]);
    strangers.sweep(NOW, 1_005);
    assert_eq!(known(&strangers), [(0, 0); 3]);
}

/// The keys say nothing about the address: another process has others.
#[test]
fn a_key_is_no_address() {
    let (one, other) = (Strangers::default(), Strangers::default());
    let address = ip("192.168.1.20");
    assert_eq!(one.of(address), one.of(address));
    assert_eq!(one.of(address), one.of(ip("::ffff:192.168.1.20")));
    assert_ne!(one.of(address), one.of(ip("192.168.1.21")));
    assert_ne!(one.of(address), other.of(address));
}

type Take = fn(&Strangers, Stranger, (&Arc<Places>, usize)) -> Result<StrangerPlace, Problem>;

#[test]
fn strangers_have_a_part_of_the_places() {
    let kinds: [(Take, usize, &str); 2] = [
        (Strangers::begin_upload, 8, "uploads"),
        (Strangers::begin_call, 4, "requests for files"),
    ];
    for (take, most, what) in kinds {
        let strangers = Strangers::default();
        let shared = Arc::<Places>::default();
        let client = |number: usize| strangers.of(ip(&format!("192.168.1.{}", number + 1)));
        let mut held = Vec::new();
        for number in 0..most {
            held.push(take(&strangers, client(number / 2), (&shared, 16)).unwrap());
        }
        let own = take(&strangers, client(0), (&shared, 16)).unwrap_err();
        assert_eq!(own.kind().status(), StatusCode::TOO_MANY_REQUESTS);
        let text = format!("2 {what} of your network connection are running, and 2 can at once");
        assert!(format!("{own:?}").contains(&text), "{own:?}");
        let all = take(&strangers, client(100), (&shared, 16)).unwrap_err();
        let text = format!(
            "{most} {what} of clients without an account are running, and {most} can at once"
        );
        assert!(format!("{all:?}").contains(&text), "{all:?}");
        // Whoever was refused holds nothing, and what is given back can be taken again.
        drop(held.pop());
        let _again = take(&strangers, client(100), (&shared, 16)).unwrap();
        held.clear();
        // The accounts come first when they have all of them.
        let _accounts = shared.take(1, (16, 16), "uploads").unwrap();
        assert!(take(&strangers, client(0), (&shared, 2)).is_err());
        assert!(take(&strangers, client(0), (&shared, 3)).is_ok());
    }
}
