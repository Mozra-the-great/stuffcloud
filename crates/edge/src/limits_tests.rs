use proptest::prelude::*;

use super::*;

/// The time does not start at 0, so a state of a quiet key is not that of a busy one.
const NOW: i64 = 1_800_000_000_000;
const SITE: &str = "holiday.example.org";

fn client(last: u8) -> IpAddr {
    IpAddr::from([192, 0, 2, last])
}

/// A client in a network of its own.
fn elsewhere(number: u8) -> IpAddr {
    IpAddr::from([203, 0, number, 1])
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
        now += 600_000;
        assert_eq!(begin(now), Ok(()));
    }
    assert_eq!(begin(now), Err(600_000));
    // Somebody else, and the same client at another site.
    assert!(attempts.begin(Some(client(2)), SITE, now).is_ok());
    assert!(
        attempts
            .begin(Some(client(1)), "other.example.org", now)
            .is_ok()
    );
    assert!(attempts.begin(None, SITE, now).is_ok());
    // Forgotten after a while.
    now += FORGOTTEN_AFTER_MS;
    for _ in 0..6 {
        assert_eq!(begin(now), Ok(()));
    }
    assert_eq!(begin(now), Err(1_000));
}

/// #104: a wait is over long before the failures are forgotten, so nobody waits for something that does not count any more. Whoever pauses for
/// that long does start anew: [`what_somebody_can_guess_in_a_day`].
#[test]
fn no_wait_lasts_until_the_failures_are_forgotten() {
    for (rule, longest) in [
        (CLIENT_RULE, 600_000),
        (LINE_RULE, 60_000),
        (NETWORK_RULE, 60_000),
    ] {
        assert_eq!(rule.delay_ms(u32::MAX), longest);
        assert!(longest < rule.window_ms);
    }
    let attempts = Attempts::new(CAPACITY);
    let begin = |now| {
        attempts
            .begin(Some(client(1)), SITE, now)
            .map(|_attempt| ())
    };
    let mut now = NOW;
    for count in 0..16 {
        now += CLIENT_RULE.delay_ms(count);
        assert_eq!(begin(now), Ok(()));
    }
    // The sixteenth wrong password is the first with the longest wait.
    assert_eq!(now - NOW, 1_023_000);
    assert_eq!(begin(now), Err(600_000));
    assert_eq!(begin(now + 599_999), Err(1));
    // One millisecond before they are forgotten the failures count, so the next one has the longest wait again.
    now += FORGOTTEN_AFTER_MS - 1;
    assert_eq!(begin(now), Ok(()));
    assert_eq!(begin(now), Err(600_000));
    now += FORGOTTEN_AFTER_MS;
    for _ in 0..6 {
        assert_eq!(begin(now), Ok(()));
    }
    assert_eq!(begin(now), Err(1_000));
}

/// #104: strangers can share a /56, so the ten minutes of a client are not those of its line.
#[test]
fn a_line_waits_for_a_minute_at_most() {
    let attempts = Attempts::new(CAPACITY);
    let mut now = NOW;
    // Each attempt is from another /64 of the line, so no client has to wait.
    let begin = |number: u16, now| {
        let address = format!("2001:db8:0:{number:x}::1").parse().unwrap();
        attempts.begin(Some(address), SITE, now).map(|_attempt| ())
    };
    for number in 0..40 {
        now += 60_000;
        assert_eq!(begin(number, now), Ok(()));
    }
    assert_eq!(begin(40, now), Err(60_000));
    assert_eq!(begin(40, now + 59_999), Err(1));
    assert_eq!(begin(40, now + 60_000), Ok(()));
}

/// The numbers of ADR 0073 and `docs/EDGE.md`.
#[test]
fn what_somebody_can_guess_in_a_day() {
    /// The most wrong passwords that are checked in a day, with the best number of them between two pauses in which they are forgotten.
    fn guesses_in_a_day(begin: impl Fn(&Attempts, usize, i64) -> Result<Attempt, i64>) -> usize {
        let end = NOW + 86_400_000;
        let with_pauses_after = |most: usize| {
            let attempts = Attempts::new(CAPACITY);
            let (mut now, mut count) = (NOW, 0);
            // Far more than there can be, so that this ends when nobody is ever refused.
            for _round in 0..20_000 {
                if now >= end {
                    return count;
                }
                match begin(&attempts, count, now) {
                    Err(wait) => now += wait,
                    Ok(_wrong) => {
                        count += 1;
                        if count % most == 0 {
                            now += FORGOTTEN_AFTER_MS;
                        }
                    }
                }
            }
            panic!("{count} wrong passwords, and the day is not over");
        };
        (1..=40)
            .chain([usize::MAX])
            .map(with_pauses_after)
            .max()
            .unwrap()
    }

    let address =
        |attempts: &Attempts, _count: usize, now| attempts.begin(Some(client(1)), SITE, now);
    // Another /64 of the /56 each time.
    let line = |attempts: &Attempts, count: usize, now| {
        let address = format!("2001:db8:0:{:x}::1", count % 256).parse().unwrap();
        attempts.begin(Some(address), SITE, now)
    };
    assert_eq!(
        (guesses_in_a_day(address), guesses_in_a_day(line)),
        (1_105, 2_403)
    );
}

/// The review of #558: an attempt that nobody checked cost the whole wait again.
#[test]
fn whoever_was_not_checked_need_not_wait_again() {
    let attempts = Attempts::new(CAPACITY);
    let begin = |now| attempts.begin(Some(client(1)), SITE, now);
    let mut now = NOW;
    for count in 0..16 {
        now += CLIENT_RULE.delay_ms(count);
        let _wrong = begin(now).unwrap();
    }
    now += 600_000;
    let busy = begin(now).unwrap();
    assert_eq!(begin(now), Err(600_000), "it counts until it is decided");
    attempts.undo(busy);
    let busy = begin(now + 1).unwrap();
    attempts.undo(busy);
    // It costs no more than before, and the next wrong one costs all of it.
    let _wrong = begin(now + 2).unwrap();
    assert_eq!(begin(now + 2), Err(600_000));
}

/// Of two attempts at the same time one is wrong and nobody checks the other: the wait is that of the wrong one, whichever is taken back.
#[test]
fn an_attempt_takes_back_only_itself() {
    const BEFORE: i64 = NOW - 5_000;
    for (first, second, undone, last_at) in [
        (NOW, NOW, &[0][..], NOW),
        (NOW, NOW, &[1], NOW),
        (NOW, NOW + 500, &[0], NOW + 500),
        (NOW, NOW + 500, &[1], NOW),
        (NOW, NOW, &[0, 1], BEFORE),
        (NOW, NOW + 500, &[0, 1], BEFORE),
        (NOW, NOW + 500, &[1, 0], BEFORE),
    ] {
        let attempts = Attempts::new(CAPACITY);
        let begin = |now| attempts.begin(Some(client(1)), SITE, now).unwrap();
        for _ in 0..4 {
            let _wrong = begin(BEFORE);
        }
        let both = [begin(first), begin(second)];
        for number in undone {
            attempts.undo(both[*number]);
        }
        let count = 6 - u32::try_from(undone.len()).unwrap();
        let expected = Failures { count, last_at };
        let tables = attempts.tables.lock().unwrap();
        for map in [&tables.clients, &tables.lines_here, &tables.networks_here] {
            let known: Vec<_> = map.values().map(Wrong::failures).collect();
            assert_eq!(known, [expected], "{undone:?}");
        }
    }
}

#[test]
fn only_the_times_of_the_last_attempts_are_kept() {
    let number = |number| Number::new(number).unwrap();
    let mut wrong = Wrong::default();
    for time in 1..=20 {
        wrong.add(number(time), i64::try_from(time).unwrap());
    }
    let numbers = |wrong: &Wrong| -> Vec<u64> {
        let known = wrong.last.iter().flatten();
        known.map(|(number, _time)| number.get()).collect()
    };
    assert_eq!(numbers(&wrong), (12..=20).rev().collect::<Vec<_>>());
    // One whose time is gone stays counted.
    wrong.take_back(number(11));
    assert_eq!((wrong.count, numbers(&wrong).len()), (20, 9));
    // The place of one that was taken back is the next to be used, so the older ones are kept.
    wrong.take_back(number(15));
    wrong.add(number(21), 21);
    assert_eq!(numbers(&wrong), [21, 20, 19, 18, 17, 16, 14, 13, 12]);
    for time in [12, 13, 14, 16, 17, 18, 19, 20, 21] {
        wrong.take_back(number(time));
    }
    // Eleven are left, and they are not forgotten for want of a time.
    let left = Failures {
        count: 11,
        last_at: 21,
    };
    assert_eq!(wrong.failures(), left);
    let mut one = Wrong::default();
    one.add(number(5), 5);
    one.take_back(number(5));
    assert_eq!((one.count, numbers(&one).len()), (0, 0));
    // `docs/EDGE.md` has the memory that follows from it.
    assert_eq!(size_of::<Wrong>(), 152);
}

/// What is known of a client, its line and its network at a site.
fn known(attempts: &Attempts, attempt: Attempt) -> [Failures; 3] {
    let tables = attempts.tables.lock().unwrap();
    let client = attempt.client.unwrap();
    [
        failures(&tables.clients, client.here),
        failures(&tables.lines_here, client.line_here),
        failures(&tables.networks_here, client.network_here),
    ]
}

/// The second review of #558: the time of a request is taken before its body is there, so an older one can come later. It changes the times of
/// everybody, and an attempt that was known by its time was not found any more.
#[test]
fn an_older_request_of_somebody_else_hides_no_attempt() {
    let from = |network: u16| {
        let address = format!("2001:db8:{network:x}::1").parse().unwrap();
        move |attempts: &Attempts, site, now| attempts.begin(Some(address), site, now)
    };
    let (visitor, other) = (from(1), from(2));
    for right in [false, true] {
        let attempts = Attempts::new(CAPACITY);
        let mut now = NOW;
        for count in 0..16 {
            now += CLIENT_RULE.delay_ms(count);
            let _wrong = visitor(&attempts, SITE, now).unwrap();
        }
        now += 600_000;
        let attempt = visitor(&attempts, SITE, now).unwrap();
        assert_eq!(known(&attempts, attempt).map(|one| one.count), [17; 3]);
        let _older = other(&attempts, "other.example.org", now - 1).unwrap();
        if right {
            attempts.succeeded(attempt);
        } else {
            attempts.undo(attempt);
        }
        let before = Failures {
            count: 16,
            last_at: now - 600_000,
        };
        let client = if right { Failures::default() } else { before };
        assert_eq!(known(&attempts, attempt), [client, before, before]);
        assert!(visitor(&attempts, SITE, now + 1_000).is_ok());
    }
}

const TEN_MINUTES_LATER: i64 = 1_800_000_600_000;

/// What becomes of an attempt.
#[derive(Debug, Clone, Copy)]
enum Fate {
    Wrong,
    Unchecked,
    Right,
}

proptest! {
    /// After an attempt was taken back everything is as if it had not been, whatever the order of the times is and whoever else tries something
    /// meanwhile. The other table never sees those attempts, only that somebody asked at that time.
    #[test]
    fn an_attempt_that_was_no_wrong_one_leaves_nothing(
        steps in prop::collection::vec(
            (
                // Two /64 in each of three /56 of one /48.
                prop::sample::select(vec![0x000_u16, 0x001, 0x100, 0x101, 0x200, 0x201]),
                prop::sample::select(vec!["a.example.org", "b.example.org"]),
                NOW..TEN_MINUTES_LATER,
                0..PER_SITE,
                prop_oneof![Just(Fate::Wrong), Just(Fate::Unchecked), Just(Fate::Right)],
            ),
            1..60,
        ),
    ) {
        let attempts = Attempts::new(CAPACITY);
        let without = Attempts {
            random: attempts.random.clone(),
            ..Attempts::new(CAPACITY)
        };
        let decide = |attempt: Attempt, fate| match fate {
            Fate::Wrong => {}
            Fate::Unchecked => attempts.undo(attempt),
            Fate::Right => {
                attempts.succeeded(attempt);
                let here = attempt.client.unwrap().here;
                let _gone = without.tables.lock().unwrap().clients.remove(&here);
            }
        };
        let mut open: Vec<(usize, Attempt, Fate)> = Vec::new();
        let mut seen = Vec::new();
        for (step, (subnet, host, now, takes, fate)) in steps.into_iter().enumerate() {
            let address = format!("2001:db8:0:{subnet:x}::1").parse().unwrap();
            without.tables.lock().unwrap().forget(now);
            if let Ok(attempt) = attempts.begin(Some(address), host, now) {
                if matches!(fate, Fate::Wrong) {
                    let client = attempt.client.unwrap();
                    let mut tables = without.tables.lock().unwrap();
                    let tables = &mut *tables;
                    for (map, key) in [
                        (&mut tables.clients, client.here),
                        (&mut tables.lines_here, client.line_here),
                        (&mut tables.networks_here, client.network_here),
                    ] {
                        map.entry(key).or_default().add(attempt.number, now);
                    }
                }
                seen.push(attempt);
                open.push((step.saturating_add(takes), attempt, fate));
            }
            open.retain(|(end, attempt, fate)| {
                if *end <= step {
                    decide(*attempt, *fate);
                }
                *end > step
            });
        }
        for (_end, attempt, fate) in open {
            decide(attempt, fate);
        }
        for attempt in seen {
            prop_assert_eq!(known(&attempts, attempt), known(&without, attempt));
        }
    }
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
            .begin(Some(elsewhere(last)), SITE, now)
            .map(|_attempt| ())
    };
    // The reserve fills up as fast as the rest, so it is two each second.
    for last in 0..30 {
        assert_eq!(begin(last, NOW), Ok(()));
    }
    assert_eq!(begin(30, NOW), Err(1_000));
    assert_eq!(
        sizes(&attempts).0,
        30,
        "a refused attempt counts for nobody"
    );
    assert_eq!(begin(30, NOW + 999), Err(1));
    assert_eq!(begin(30, NOW + 1_000), Ok(()));
    assert_eq!(begin(31, NOW + 1_000), Ok(()));
    assert_eq!(begin(32, NOW + 1_000), Err(1_000));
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
            .begin(Some(elsewhere(last)), SITE, NOW + 3_600_000)
            .unwrap();
    }
    assert_eq!(attempts.begin(Some(elsewhere(40)), SITE, NOW), Err(1_000));
    assert!(
        attempts
            .begin(Some(elsewhere(40)), SITE, NOW + 1_000)
            .is_ok()
    );
}

#[test]
fn what_is_over_is_forgotten() {
    let attempts = Attempts::new(CAPACITY);
    let _one = attempts.begin(Some(client(1)), SITE, NOW).unwrap();
    assert_eq!(sizes(&attempts), (1, 1));
    let _other = attempts
        .begin(Some(client(2)), "other.example.org", NOW + 999)
        .unwrap();
    assert_eq!(sizes(&attempts), (2, 2));
    let _other = attempts
        .begin(Some(client(2)), "other.example.org", NOW + 1_000)
        .unwrap();
    assert_eq!(sizes(&attempts), (2, 1));
    let _other = attempts
        .begin(
            Some(client(2)),
            "other.example.org",
            NOW + FORGOTTEN_AFTER_MS,
        )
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

/// A /56 is what one home gets. Its 256 networks together must not use up the pace of a site.
#[test]
fn the_networks_of_one_line_count_together() {
    let attempts = Attempts::new(CAPACITY);
    let from = |network: u16, now| {
        let address = format!("2001:db8:0:{network:x}::1").parse().unwrap();
        attempts.begin(Some(address), SITE, now).map(|_attempt| ())
    };
    // Slow enough for the pace of the /48.
    let mut now = NOW;
    for network in 0x100..0x115 {
        now += 2_000;
        assert_eq!(from(network, now), Ok(()), "{network:x}");
    }
    assert_eq!(from(0x1ff, now), Err(1_000));
    assert_eq!(from(0x200, now), Ok(()), "the next line");
    // The longer one of two waits counts.
    assert_eq!(from(0x1ff, now + 1_000), Ok(()));
    assert_eq!(from(0x1fe, now + 1_000), Err(2_000));
}

/// An attempt with a wrong password: was it admitted?
fn wrong(attempts: &Attempts, address: IpAddr, now: i64) -> bool {
    attempts.begin(Some(address), SITE, now).is_ok()
}

/// A visitor with the right password, who tries once.
fn right(attempts: &Attempts, address: IpAddr, now: i64) -> bool {
    let attempt = attempts.begin(Some(address), SITE, now);
    if let Ok(attempt) = attempt {
        attempts.succeeded(attempt);
    }
    attempt.is_ok()
}

/// An address in line `line` of the /48 number `network`.
fn in_48(network: u16, line: u8) -> IpAddr {
    IpAddr::from([0x2001, 0xdb8, network, u16::from(line) << 8, 0, 0, 0, 1])
}

/// Eight lines, others in the next second: more than any pace lets through, and each one waits for less than it is quiet.
fn some_of_256(second: i64) -> impl Iterator<Item = u8> {
    let group = second.rem_euclid(32);
    (0..=255).filter(move |line| i64::from(line / 8) == group)
}

/// The review of #520: 256 lines with four attempts a second together kept everybody else out.
#[test]
fn one_network_cannot_keep_others_out() {
    let of_48: fn(u8) -> IpAddr = |line| in_48(1, line);
    let of_24: fn(u8) -> IpAddr = |last| client(last);
    for attacker in [of_48, of_24] {
        let attempts = Attempts::new(CAPACITY);
        let mut admitted = 0;
        for second in 0..600_i64 {
            let now = NOW + second * 1_000;
            for line in some_of_256(second) {
                admitted += i32::from(wrong(&attempts, attacker(line), now));
            }
            let visitor = elsewhere(u8::try_from(second % 256).unwrap());
            assert!(right(&attempts, visitor, now), "second {second}");
        }
        // 15 at once, and one more every two seconds.
        assert_eq!(admitted, 15 + 299);
    }
}

/// Ten networks fill what a site has for everybody. Each of them gets three attempts out of the reserve and no more.
#[test]
fn a_few_networks_cannot_keep_others_out_for_long() {
    let attempts = Attempts::new(CAPACITY);
    let mut refused = Vec::new();
    for second in 0..1_800_i64 {
        let now = NOW + second * 1_000;
        for line in some_of_256(second) {
            for network in 0..10 {
                let _admitted = wrong(&attempts, in_48(network, line), now);
            }
        }
        let visitor = elsewhere(u8::try_from(second % 256).unwrap());
        if !right(&attempts, visitor, now) {
            refused.push(second);
        }
    }
    assert!(refused.iter().all(|second| *second < 30), "{refused:?}");
}

/// Whoever mistyped twice still gets something of the reserve, and somebody in a network with three wrong passwords does not.
#[test]
fn the_reserve_is_for_networks_with_few_wrong_passwords() {
    let attempts = Attempts::new(CAPACITY);
    for number in 0..15 {
        assert!(wrong(&attempts, elsewhere(number), NOW));
    }
    // Now the reserve is all there is.
    for last in 0..3 {
        assert!(wrong(&attempts, client(last), NOW), "{last}");
    }
    assert!(!right(&attempts, client(9), NOW));
    // Right ones do not count, and neither do those that nobody checked.
    for last in 0..5 {
        assert!(right(&attempts, in_48(1, last), NOW));
        let attempt = attempts.begin(Some(in_48(2, last)), SITE, NOW).unwrap();
        attempts.undo(attempt);
    }
    // 13 of 15 are gone, and the last two are for others.
    assert!(right(&attempts, elsewhere(40), NOW));
    assert!(right(&attempts, elsewhere(41), NOW));
    assert!(!right(&attempts, elsewhere(42), NOW));
}

#[test]
fn a_network_is_remembered_for_six_hours() {
    for (later, quiet) in [(NOW + 21_599_999, false), (NOW + 21_600_000, true)] {
        let attempts = Attempts::new(CAPACITY);
        for last in 0..3 {
            assert!(wrong(&attempts, client(last), NOW));
        }
        for number in 0..15 {
            assert!(wrong(&attempts, elsewhere(number), later));
        }
        assert_eq!(right(&attempts, client(9), later), quiet);
    }
}

#[test]
fn a_network_has_a_pace_at_a_site_and_one_over_all() {
    let attempts = Attempts::new(CAPACITY);
    let enter = |line, site: usize, now| {
        let attempt = attempts.begin(Some(in_48(1, line)), &format!("s{site}.example.org"), now)?;
        attempts.succeeded(attempt);
        Ok::<(), i64>(())
    };
    for line in 0..15 {
        assert_eq!(enter(line, 0, NOW), Ok(()));
    }
    assert_eq!(enter(15, 0, NOW), Err(2_000));
    assert_eq!(enter(15, 0, NOW + 1_999), Err(1));
    // The refused ones cost nothing: 45 are left for other sites.
    for line in 0..45 {
        assert_eq!(enter(line, usize::from(line) + 1, NOW), Ok(()), "{line}");
    }
    assert_eq!(enter(50, 99, NOW), Err(200));
    assert_eq!(enter(50, 99, NOW + 200), Ok(()));
    assert_eq!(enter(15, 0, NOW + 2_000), Ok(()));
}

/// However many networks there are: each table has its largest size, and what is over is forgotten.
#[test]
fn many_networks_need_no_more_memory() {
    let attempts = Attempts::new(20);
    for network in 0..1_000_u16 {
        let now = NOW + i64::from(network) * 1_000;
        assert!(wrong(&attempts, in_48(network, 0), now));
    }
    let sizes = || {
        let tables = attempts.tables.lock().unwrap();
        [
            tables.networks_here.len(),
            tables.network_paces.len(),
            tables.networks.len(),
            tables.sites.len(),
            tables.reserves.len(),
        ]
    };
    // The paces of the others are idle again already.
    assert_eq!(sizes(), [20, 2, 1, 1, 0]);
    let _other = attempts.begin(None, "other.example.org", NOW + 30_000_000);
    assert_eq!(sizes(), [0, 0, 0, 1, 0]);
}

/// Whoever has a hundred sites knows a hundred right passwords.
#[test]
fn right_passwords_at_many_sites_have_a_pace_too() {
    let attempts = Attempts::new(CAPACITY);
    let enter = |address: &str, site: usize, now| {
        let address = Some(address.parse().unwrap());
        let attempt = attempts.begin(address, &format!("s{site}.example.org"), now)?;
        attempts.succeeded(attempt);
        Ok::<(), i64>(())
    };
    for site in 0..30 {
        assert_eq!(enter("2001:db8:0:100::1", site, NOW), Ok(()));
    }
    assert_eq!(enter("2001:db8:0:101::1", 30, NOW), Err(1_000));
    assert_eq!(enter("2001:db8:0:200::1", 30, NOW), Ok(()));
    assert_eq!(enter("2001:db8:0:101::1", 30, NOW + 999), Err(1));
    assert_eq!(enter("2001:db8:0:101::1", 30, NOW + 1_000), Ok(()));
    assert_eq!(attempts.tables.lock().unwrap().lines_here.len(), 1);
    // They were no wrong ones, so each attempt forgets the one before. Only the paces are left, and a minute later not even they.
    assert_eq!(enter("2001:db8:0:200::1", 31, NOW + 60_000), Ok(()));
    let tables = attempts.tables.lock().unwrap();
    assert_eq!((tables.lines_here.len(), tables.lines.len()), (1, 1));
}

/// Otherwise a few wrong passwords of one visitor would keep out all others.
#[test]
fn clients_that_nobody_knows_share_only_the_pace_of_the_site() {
    let attempts = Attempts::new(CAPACITY);
    for _ in 0..30 {
        let attempt = attempts.begin(None, SITE, NOW).unwrap();
        attempts.undo(attempt);
        attempts.succeeded(attempt);
    }
    assert_eq!(attempts.begin(None, SITE, NOW), Err(1_000));
    assert!(attempts.begin(None, "other.example.org", NOW).is_ok());
    assert_eq!(sizes(&attempts), (0, 2));
}

/// An attempt at a site.
fn at(site: u64) -> Attempt {
    Attempt {
        client: None,
        site,
        number: Number::MIN,
    }
}

#[tokio::test]
async fn a_password_is_compared_in_its_normal_form() {
    let checks = Checks::new(1, MAX_WAIT);
    let stored = hash_of("caf\u{e9}");
    let check = |password: &str| checks.check(at(1), password.to_owned(), stored.clone());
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
        let answer = checks.check(at(1), String::new(), stored.to_owned()).await;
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
    let check = || checks.check(at(1), "right".to_owned(), stored.clone());
    assert_eq!(check().await, Err(NotChecked::Busy));
    drop(taken);
    assert_eq!(check().await, Ok(true));
    assert_eq!(
        checks.places.available_permits(),
        2,
        "the places are given back"
    );
    assert_eq!(checks.queue.available_permits(), 16);
    // With a full queue nobody waits at all.
    let _full = checks.queue.acquire_many(16).await.unwrap();
    assert_eq!(check().await, Err(NotChecked::Busy));
}

/// One site never has more than one place, and its others do not stand in the queue for the places.
#[tokio::test]
async fn the_attempts_for_one_site_take_turns() {
    let checks = Arc::new(Checks::new(2, Duration::from_secs(8)));
    let stored = hash_of("right");
    let taken = Arc::clone(&checks.places)
        .acquire_many_owned(2)
        .await
        .unwrap();
    let start = |site| {
        let (checks, stored) = (Arc::clone(&checks), stored.clone());
        tokio::spawn(async move { checks.check(at(site), "right".to_owned(), stored).await })
    };
    let waiting: Vec<_> = (0..8).map(|_| start(1)).collect();
    // This test has one thread, so all of them run until they wait.
    tokio::task::yield_now().await;
    assert_eq!(checks.queue.available_permits(), 15);
    assert_eq!(start(1).await.unwrap(), Err(NotChecked::Busy), "the ninth");
    let other = start(2);
    tokio::task::yield_now().await;
    assert_eq!(checks.queue.available_permits(), 14);
    drop(taken);
    for check in waiting.into_iter().chain([other]) {
        assert_eq!(check.await.unwrap(), Ok(true));
    }
    assert_eq!(start(3).await.unwrap(), Ok(true));
    let sites: Vec<u64> = checks.turns.lock().unwrap().keys().copied().collect();
    assert_eq!(sites, [3], "the others are forgotten");
}
