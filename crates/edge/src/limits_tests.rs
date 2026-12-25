use super::*;

/// The time does not start at 0, so a state of a quiet key is not that of a busy one.
const NOW: i64 = 1_800_000_000_000;
const SITE: &str = "holiday.example.org";

fn client(last: u8) -> IpAddr {
    IpAddr::from([192, 0, 2, last])
}

fn sizes(attempts: &Attempts) -> (usize, usize) {
    let tables = attempts.tables.lock().unwrap();
    (tables.clients.len(), tables.sites.len())
}

#[test]
fn a_client_waits_longer_after_each_wrong_password_and_is_never_locked_out() {
    let attempts = Attempts::new(CAPACITY);
    let begin = |now| {
        attempts
            .begin(Some(client(1)), SITE, now)
            .map(|_attempt| ())
    };
    for _ in 0..5 {
        assert_eq!(begin(NOW), Ok(()));
    }
    assert_eq!(begin(NOW), Ok(()), "the wait begins after the sixth");
    assert_eq!(begin(NOW), Err(1_000));
    assert_eq!(begin(NOW + 999), Err(1), "a refused attempt costs nothing");
    assert_eq!(begin(NOW + 1_000), Ok(()));
    assert_eq!(begin(NOW + 1_000), Err(2_000));
    let mut now = NOW + 1_000;
    for _ in 0..20 {
        now += 60_000;
        assert_eq!(begin(now), Ok(()));
    }
    assert_eq!(begin(now), Err(60_000));
    // Somebody else, and the same client at another site.
    assert!(attempts.begin(Some(client(2)), SITE, now).is_ok());
    assert!(
        attempts
            .begin(Some(client(1)), "other.example.org", now)
            .is_ok()
    );
    assert!(attempts.begin(None, SITE, now).is_ok());
    // Forgotten after a quarter of an hour.
    now += 900_000;
    for _ in 0..6 {
        assert_eq!(begin(now), Ok(()));
    }
    assert_eq!(begin(now), Err(1_000));
}

#[test]
fn a_right_password_starts_anew_and_an_unchecked_one_does_not_count() {
    let attempts = Attempts::new(CAPACITY);
    let mut last = attempts.begin(Some(client(1)), SITE, NOW).unwrap();
    for _ in 0..5 {
        last = attempts.begin(Some(client(1)), SITE, NOW).unwrap();
    }
    assert!(attempts.begin(Some(client(1)), SITE, NOW).is_err());
    attempts.undo(last);
    last = attempts.begin(Some(client(1)), SITE, NOW).unwrap();
    assert!(attempts.begin(Some(client(1)), SITE, NOW).is_err());
    attempts.succeeded(last);
    for _ in 0..6 {
        assert!(attempts.begin(Some(client(1)), SITE, NOW).is_ok());
    }
    assert!(attempts.begin(Some(client(1)), SITE, NOW).is_err());
    attempts.succeeded(last);
    // Nothing is left to take back.
    attempts.undo(last);
    assert_eq!(sizes(&attempts).0, 0);
}

#[test]
fn one_client_has_a_whole_ipv6_network() {
    let attempts = Attempts::new(CAPACITY);
    let from = |address: &str| attempts.begin(Some(address.parse().unwrap()), SITE, NOW);
    for last in 0..6 {
        assert!(from(&format!("2001:db8:0:1::{last}")).is_ok());
    }
    assert!(from("2001:db8:0:1:ffff::1").is_err());
    assert!(from("2001:db8:0:2::1").is_ok());
}

#[test]
fn a_site_takes_a_burst_and_then_two_attempts_a_second() {
    let attempts = Attempts::new(CAPACITY);
    let begin = |last, now| {
        attempts
            .begin(Some(client(last)), SITE, now)
            .map(|_attempt| ())
    };
    for last in 0..30 {
        assert_eq!(begin(last, NOW), Ok(()));
    }
    assert_eq!(begin(30, NOW), Err(500));
    assert_eq!(
        sizes(&attempts).0,
        30,
        "a refused attempt counts for nobody"
    );
    assert_eq!(begin(30, NOW + 500), Ok(()));
    assert_eq!(begin(31, NOW + 500), Err(500));
    assert!(
        attempts
            .begin(Some(client(32)), "other.example.org", NOW)
            .is_ok()
    );
}

#[test]
fn a_clock_that_is_set_back_keeps_nobody_waiting() {
    let attempts = Attempts::new(CAPACITY);
    for last in 0..30 {
        let _one = attempts
            .begin(Some(client(last)), SITE, NOW + 3_600_000)
            .unwrap();
    }
    assert_eq!(attempts.begin(Some(client(40)), SITE, NOW), Err(500));
    assert!(attempts.begin(Some(client(40)), SITE, NOW + 500).is_ok());
}

#[test]
fn what_is_over_is_forgotten() {
    let attempts = Attempts::new(CAPACITY);
    let _one = attempts.begin(Some(client(1)), SITE, NOW).unwrap();
    assert_eq!(sizes(&attempts), (1, 1));
    let _other = attempts
        .begin(Some(client(2)), "other.example.org", NOW + 499)
        .unwrap();
    assert_eq!(sizes(&attempts), (2, 2));
    let _other = attempts
        .begin(Some(client(2)), "other.example.org", NOW + 500)
        .unwrap();
    assert_eq!(sizes(&attempts), (2, 1));
    let _other = attempts
        .begin(Some(client(2)), "other.example.org", NOW + 900_000)
        .unwrap();
    assert_eq!(sizes(&attempts), (1, 1));
}

#[test]
fn the_tables_have_a_largest_size_and_the_oldest_goes() {
    let attempts = Attempts::new(2);
    let begin = |last, site, now| attempts.begin(Some(client(last)), site, now).unwrap();
    // The first client is over its free ones, but it was quiet longest.
    for _ in 0..6 {
        let _one = begin(1, "a.example.org", NOW);
    }
    let _two = begin(2, "b.example.org", NOW + 1);
    assert_eq!(sizes(&attempts), (2, 2));
    assert!(
        attempts
            .begin(Some(client(1)), "a.example.org", NOW + 2)
            .is_err()
    );
    let _three = begin(3, "c.example.org", NOW + 2);
    assert_eq!(sizes(&attempts), (2, 2));
    assert!(
        attempts
            .begin(Some(client(1)), "a.example.org", NOW + 3)
            .is_ok()
    );
}

/// With 8 KiB of memory and one iteration: the tests are about the rest.
fn hash_of(password: &str) -> String {
    use argon2::password_hash::PasswordHasher as _;
    let params = argon2::Params::new(8, 1, 1, None).unwrap();
    Argon2::from(params)
        .hash_password_with_salt(password.as_bytes(), b"a salt of a test")
        .unwrap()
        .to_string()
}

#[tokio::test]
async fn a_password_is_compared_in_its_normal_form() {
    let checks = Checks::new(1, MAX_WAIT);
    let stored = hash_of("caf\u{e9}");
    let check = |password: &str| checks.check(password.to_owned(), stored.clone());
    assert_eq!(check("caf\u{e9}").await, Ok(true));
    assert_eq!(check("cafe\u{301}").await, Ok(true));
    assert_eq!(check("cafe").await, Ok(false));
    assert_eq!(check("").await, Ok(false));
}

/// `tests/serving/test_edge.py` has no Argon2 of its own.
#[test]
fn the_hash_of_the_serving_tests() {
    let stored = include_str!("../../../tests/serving/password-hash.txt");
    assert_eq!(stored.trim(), hash_of("open sesame"));
}

#[tokio::test]
async fn a_hash_that_cannot_be_used_lets_nobody_in() {
    let checks = Checks::new(1, MAX_WAIT);
    let foreign = "$scrypt$ln=1,r=8,p=1$c2FsdHNhbHRzYWx0$aGFzaGhhc2hoYXNoaGFzaA";
    for stored in ["", "plain", foreign] {
        let answer = checks.check(String::new(), stored.to_owned()).await;
        assert!(matches!(answer, Err(NotChecked::Broken(_))), "{answer:?}");
    }
}

#[tokio::test]
async fn checks_wait_for_a_place_and_not_for_ever() {
    let checks = Arc::new(Checks::new(2, Duration::from_millis(20)));
    let stored = hash_of("right");
    let taken = Arc::clone(&checks.places)
        .acquire_many_owned(2)
        .await
        .unwrap();
    let check = || checks.check("right".to_owned(), stored.clone());
    assert_eq!(check().await, Err(NotChecked::Busy));
    drop(taken);
    assert_eq!(check().await, Ok(true));
    assert_eq!(
        checks.places.available_permits(),
        2,
        "the places are given back"
    );
    assert_eq!(checks.queue.available_permits(), 18);
    // With a full queue nobody waits at all.
    let _full = checks.queue.acquire_many(18).await.unwrap();
    assert_eq!(check().await, Err(NotChecked::Busy));
}
