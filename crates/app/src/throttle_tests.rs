//! Tests of [`crate::throttle`].

use std::net::IpAddr;

use super::*;

fn client(text: &str) -> Bucket {
    Bucket::of(text.parse::<IpAddr>().unwrap())
}

fn entry(table: &Table<Bucket>, key: Bucket) -> Option<Entry> {
    table.lock().get(&key).copied()
}

fn account_entry(throttles: &Throttles, key: AccountKey) -> Option<Entry> {
    throttles.accounts.lock().get(&key).copied()
}

/// A failed login attempt, the way the handlers make one.
fn fail_login(throttles: &Throttles, from: Bucket, key: AccountKey, now: i64) -> Result<(), i64> {
    throttles.reserve_login(from, key, true, now)?.failed(now);
    Ok(())
}

#[test]
fn the_rules_have_their_documented_values() {
    assert_eq!(
        CLIENT_RULE,
        Rule {
            free: 20,
            base_ms: 1000,
            max_ms: 900_000,
            window_ms: 3_600_000,
        }
    );
    assert_eq!(
        ACCOUNT_RULE,
        Rule {
            free: 10,
            base_ms: 1000,
            max_ms: 900_000,
            window_ms: 3_600_000,
        }
    );
    assert_eq!(
        REGISTER_RULE,
        Rule {
            free: 5,
            base_ms: 60_000,
            max_ms: 3_600_000,
            window_ms: 21_600_000,
        }
    );
    assert_eq!(
        UNOPENED_RULE,
        Rule {
            free: 5,
            base_ms: 1000,
            max_ms: 60_000,
            window_ms: 3_600_000,
        }
    );
    assert_eq!(KNOWN_FOR_MS, 2_592_000_000);
    assert_eq!(CAPACITY, 50_000);
    assert_eq!(KNOWN_PER_ACCOUNT, 16);
    assert_eq!(EVICTION_SHARE, 16);
}

#[test]
fn account_keys_ignore_case_and_whitespace_and_ids_are_their_own() {
    assert_eq!(account_key(" Alice "), account_key("alice"));
    assert_ne!(account_key("alice"), account_key("bob"));
    assert_eq!(id_key(7), AccountKey::Id(7));
    assert_ne!(id_key(7), id_key(8));
    assert_eq!(in_session_key(7), AccountKey::InSession(7));
    assert_ne!(in_session_key(7), id_key(7));
    assert!(matches!(account_key("7"), AccountKey::Typed(_)));
}

#[test]
fn parallel_attempts_of_one_account_get_exactly_its_free_failures_plus_one() {
    let throttles = Throttles::default();
    let key = account_key("alice");
    let mut running = Vec::new();
    let mut refused = Vec::new();
    for n in 0..40 {
        match throttles.reserve_login(client(&format!("198.51.100.{n}")), key, true, 0) {
            Ok(reservation) => running.push(reservation),
            Err(wait) => refused.push(wait),
        }
    }
    assert_eq!(running.len(), 11);
    // The refused ones were told to wait the delay of the running ones, and nothing of theirs
    // is counted: their addresses are not even in the table.
    assert_eq!(refused.first(), Some(&1000));
    assert!(refused.iter().all(|wait| *wait >= 1000));
    assert_eq!(throttles.sizes()[0], 11);
    for reservation in running {
        reservation.failed(0);
    }
    assert_eq!(
        account_entry(&throttles, key),
        Some(Entry {
            failures: Failures {
                count: 11,
                last_at: 0
            },
            in_flight: 0
        })
    );
    // Now the plain wait applies, and after it one attempt at a time.
    assert_eq!(
        throttles
            .reserve_login(client("203.0.113.1"), key, true, 999)
            .err(),
        Some(1)
    );
    let one = throttles
        .reserve_login(client("203.0.113.1"), key, true, 1000)
        .unwrap();
    assert_eq!(
        throttles
            .reserve_login(client("203.0.113.2"), key, true, 1000)
            .err(),
        Some(2000)
    );
    one.failed(1000);
    assert_eq!(
        throttles
            .reserve_login(client("203.0.113.2"), key, true, 1000)
            .err(),
        Some(2000)
    );
}

#[test]
fn parallel_attempts_of_one_address_get_exactly_its_free_failures_plus_one() {
    let throttles = Throttles::default();
    let a = client("192.0.2.1");
    let mut running = Vec::new();
    for n in 0..40 {
        if let Ok(reservation) = throttles.reserve_login(a, account_key(&format!("u{n}")), true, 0)
        {
            running.push(reservation);
        }
    }
    assert_eq!(running.len(), 21);
    assert_eq!(throttles.sizes()[1], 21);
    drop(running);
    // Dropped unsettled: every one counts as a failure.
    assert_eq!(entry(&throttles.clients, a).unwrap().failures.count, 21);
    assert_eq!(
        throttles.reserve_client(a, 0).err(),
        Some(1000),
        "the address rule now refuses"
    );
    // Another address and the same /64 behave as before.
    assert!(throttles.reserve_client(client("192.0.2.2"), 0).is_ok());
    let first = throttles.reserve_client(client("2001:db8::1"), 0).unwrap();
    first.failed(0);
    assert_eq!(
        entry(&throttles.clients, client("2001:db8::2")).map(|e| e.failures.count),
        Some(1)
    );
}

#[test]
fn a_refused_account_gives_the_address_its_place_back() {
    let throttles = Throttles::default();
    let key = account_key("alice");
    for n in 0..11 {
        fail_login(&throttles, client(&format!("198.51.100.{n}")), key, 0).unwrap();
    }
    let a = client("192.0.2.9");
    assert_eq!(throttles.reserve_login(a, key, true, 0).err(), Some(1000));
    assert_eq!(entry(&throttles.clients, a), None);
}

#[test]
fn a_refund_counts_nothing_and_a_success_forgets_the_account_only() {
    let throttles = Throttles::default();
    let key = account_key("alice");
    let a = client("192.0.2.1");
    throttles.reserve_login(a, key, true, 0).unwrap().refund();
    assert_eq!(throttles.sizes(), [0, 0, 0, 0, 0]);
    for _ in 0..5 {
        fail_login(&throttles, a, key, 0).unwrap();
    }
    throttles.reserve_login(a, key, true, 0).unwrap().refund();
    assert_eq!(entry(&throttles.clients, a).unwrap().failures.count, 5);
    throttles
        .reserve_login(a, key, true, 10)
        .unwrap()
        .succeeded(10);
    assert_eq!(account_entry(&throttles, key), None);
    assert_eq!(
        entry(&throttles.clients, a),
        Some(Entry {
            failures: Failures {
                count: 5,
                last_at: 0
            },
            in_flight: 0
        })
    );
    assert_eq!(throttles.sizes(), [1, 0, 0, 1, 0]);
}

#[test]
fn a_blocked_attempt_costs_the_address_a_failure_and_the_account_nothing() {
    let throttles = Throttles::default();
    let key = account_key("alice");
    let a = client("192.0.2.1");
    for _ in 0..3 {
        fail_login(&throttles, a, key, 0).unwrap();
    }
    throttles
        .reserve_login(a, key, true, 10)
        .unwrap()
        .blocked(10);
    // The address paid one failure (at the time of the attempt), the account none, and nothing is
    // left running.
    assert_eq!(
        entry(&throttles.clients, a),
        Some(Entry {
            failures: Failures {
                count: 4,
                last_at: 10
            },
            in_flight: 0
        })
    );
    assert_eq!(
        account_entry(&throttles, key),
        Some(Entry {
            failures: Failures {
                count: 3,
                last_at: 0
            },
            in_flight: 0
        })
    );
}

#[test]
fn blocked_attempts_are_throttled_per_address_and_a_refund_is_not() {
    let throttles = Throttles::default();
    let key = account_key("alice");
    let a = client("192.0.2.1");
    // 20 free failures plus the one that makes the next wait: 21 attempts get through.
    for n in 0..21 {
        throttles
            .reserve_login(a, key, true, 0)
            .unwrap_or_else(|wait| panic!("{n}: {wait}"))
            .blocked(0);
    }
    assert_eq!(throttles.reserve_login(a, key, true, 0).err(), Some(1000));
    // The same number of refunds never throttles anybody.
    let other = client("192.0.2.2");
    for _ in 0..100 {
        throttles
            .reserve_login(other, key, true, 0)
            .unwrap()
            .refund();
    }
    assert_eq!(entry(&throttles.clients, other), None);
    // The account's own rule never moved.
    assert_eq!(account_entry(&throttles, key), None);
}

#[test]
fn a_blocked_client_only_reservation_has_no_account_to_refund() {
    let throttles = Throttles::default();
    let a = client("192.0.2.1");
    throttles.reserve_client(a, 5).unwrap().blocked(5);
    assert_eq!(
        entry(&throttles.clients, a),
        Some(Entry {
            failures: Failures {
                count: 1,
                last_at: 5
            },
            in_flight: 0
        })
    );
    assert_eq!(throttles.sizes(), [1, 0, 0, 0, 0]);
}

#[test]
fn a_success_keeps_the_places_of_other_running_attempts() {
    let throttles = Throttles::default();
    let key = account_key("alice");
    let other = throttles
        .reserve_login(client("198.51.100.1"), key, true, 0)
        .unwrap();
    throttles
        .reserve_login(client("198.51.100.2"), key, true, 0)
        .unwrap()
        .succeeded(0);
    assert_eq!(
        account_entry(&throttles, key),
        Some(Entry {
            failures: Failures::default(),
            in_flight: 1
        })
    );
    other.failed(5);
    assert_eq!(
        account_entry(&throttles, key),
        Some(Entry {
            failures: Failures {
                count: 1,
                last_at: 5
            },
            in_flight: 0
        })
    );
}

#[test]
fn an_added_account_key_counts_with_the_others() {
    let throttles = Throttles::default();
    let a = client("192.0.2.1");
    let mut reservation = throttles
        .reserve_login(a, account_key("alice"), true, 0)
        .unwrap();
    reservation.add_account(id_key(1), 0).unwrap();
    reservation.failed(0);
    assert_eq!(
        account_entry(&throttles, id_key(1)).unwrap().failures.count,
        1
    );
    // Ten failures by name and address together throttle the account under any name.
    for n in 0..10 {
        let typed = if n % 2 == 0 {
            "alice"
        } else {
            "alice@example.com"
        };
        let mut reservation = throttles
            .reserve_login(
                client(&format!("198.51.100.{n}")),
                account_key(typed),
                true,
                0,
            )
            .unwrap();
        reservation.add_account(id_key(1), 0).unwrap();
        reservation.failed(0);
    }
    let mut fresh = throttles
        .reserve_login(
            client("203.0.113.1"),
            account_key("ALICE@example.org"),
            true,
            0,
        )
        .unwrap();
    assert_eq!(fresh.add_account(id_key(1), 0), Err(1000));
    fresh.failed(0);
    // The refused key took no place and got no failure.
    assert_eq!(
        account_entry(&throttles, id_key(1)).unwrap().failures.count,
        11
    );
    assert_eq!(
        account_entry(&throttles, account_key("ALICE@example.org"))
            .unwrap()
            .failures
            .count,
        1
    );
}

#[test]
fn a_known_address_skips_the_account_rule_but_its_failures_count() {
    let throttles = Throttles::default();
    let key = account_key("alice");
    let home = client("192.0.2.7");
    throttles
        .reserve_login(home, key, true, 0)
        .unwrap()
        .succeeded(0);
    for n in 0..12 {
        let _ = fail_login(&throttles, client(&format!("198.51.100.{n}")), key, 100);
    }
    assert!(
        throttles
            .reserve_login(client("203.0.113.9"), key, true, 100)
            .is_err()
    );
    // Exempt: no place taken, but the failure is booked on the account too.
    fail_login(&throttles, home, key, 100).unwrap();
    assert_eq!(
        account_entry(&throttles, key).unwrap(),
        Entry {
            failures: Failures {
                count: 12,
                last_at: 100
            },
            in_flight: 0
        }
    );
    // Not when exemptions are off for the attempt (an unlisted proxy).
    assert!(throttles.reserve_login(home, key, false, 100).is_err());
    // The exemption ends after 30 days.
    assert!(throttles.is_known(key, home, KNOWN_FOR_MS - 1));
    assert!(!throttles.is_known(key, home, KNOWN_FOR_MS));
    assert!(
        throttles
            .reserve_login(home, key, true, KNOWN_FOR_MS - 1)
            .is_ok()
    );
}

#[test]
fn without_exemptions_a_login_makes_nothing_known() {
    let throttles = Throttles::default();
    let mut reservation = throttles
        .reserve_login(client("172.18.0.3"), account_key("alice"), false, 0)
        .unwrap();
    reservation.add_account(id_key(1), 0).unwrap();
    reservation.succeeded(0);
    assert_eq!(throttles.sizes()[3], 0);
    let mut reservation = throttles
        .reserve_login(client("192.0.2.1"), account_key("alice"), true, 0)
        .unwrap();
    reservation.add_account(id_key(1), 0).unwrap();
    reservation.succeeded(0);
    assert_eq!(throttles.sizes()[3], 2);
    assert!(throttles.is_known(id_key(1), client("192.0.2.1"), 0));
    assert!(!throttles.is_known(id_key(2), client("192.0.2.1"), 0));
}

#[test]
fn a_reservation_of_the_client_alone_takes_exemptions_and_remembered_keys_on_success() {
    let throttles = Throttles::default();
    let home = client("192.0.2.7");
    let typed = account_key("alice");
    // Without exemptions (the default of `reserve_client`) nothing becomes known.
    let mut reservation = throttles.reserve_client(home, 0).unwrap();
    reservation.add_account(id_key(1), 0).unwrap();
    reservation.remember(typed);
    reservation.succeeded(0);
    assert_eq!(throttles.sizes()[3], 0);
    // With them the account and every remembered key become known for the address; the
    // remembered key took no place and holds nothing afterwards.
    let mut reservation = throttles
        .reserve_client(home, 0)
        .unwrap()
        .with_exemptions(true);
    reservation.add_account(id_key(1), 0).unwrap();
    reservation.remember(typed);
    assert!(account_entry(&throttles, typed).is_none());
    reservation.succeeded(0);
    assert_eq!(throttles.sizes()[3], 2);
    assert!(throttles.is_known(id_key(1), home, 0));
    assert!(throttles.is_known(typed, home, 0));
    assert!(account_entry(&throttles, typed).is_none());
    // The known address skips the account rule of the id key in a later attempt.
    for n in 0..12 {
        let _ = fail_login(
            &throttles,
            client(&format!("198.51.100.{n}")),
            id_key(1),
            100,
        );
    }
    assert!(
        throttles
            .reserve_client(client("203.0.113.9"), 100)
            .unwrap()
            .with_exemptions(true)
            .add_account(id_key(1), 100)
            .is_err()
    );
    let mut again = throttles
        .reserve_client(home, 100)
        .unwrap()
        .with_exemptions(true);
    again.add_account(id_key(1), 100).unwrap();
    again.refund();
}

#[test]
fn known_addresses_are_capped_per_account_and_never_pushed_out_by_others() {
    let mut known = KnownTable::default();
    let alice = account_key("alice");
    for n in 0..16_i64 {
        known.record(alice, client(&format!("192.0.2.{n}")), n, 100);
    }
    assert_eq!(known.pairs, 16);
    // A repeated login refreshes its own entry.
    known.record(alice, client("192.0.2.0"), 50, 100);
    assert_eq!(known.pairs, 16);
    // The 17th address replaces the account's own oldest (192.0.2.1 at 1).
    known.record(alice, client("192.0.2.200"), 60, 100);
    assert_eq!(known.pairs, 16);
    assert!(known.is_known(alice, client("192.0.2.200"), 60));
    assert!(!known.is_known(alice, client("192.0.2.1"), 60));
    assert!(known.is_known(alice, client("192.0.2.0"), 60));
    assert!(known.is_known(alice, client("192.0.2.2"), 60));
    // A full table takes no new pair, and drops nothing for it.
    let mut full = KnownTable::default();
    full.record(alice, client("192.0.2.1"), 0, 2);
    full.record(account_key("bob"), client("192.0.2.2"), 0, 2);
    full.record(account_key("eve"), client("192.0.2.3"), 1, 2);
    full.record(alice, client("192.0.2.4"), 1, 2);
    assert_eq!(full.pairs, 2);
    assert!(full.is_known(alice, client("192.0.2.1"), 1));
    assert!(full.is_known(account_key("bob"), client("192.0.2.2"), 1));
    assert!(!full.is_known(account_key("eve"), client("192.0.2.3"), 1));
    // The sweep frees room: exactly 30 days old is gone.
    full.record(alice, client("192.0.2.1"), 10, 2);
    assert_eq!(full.sweep(KNOWN_FOR_MS), 1);
    assert_eq!(full.pairs, 1);
    assert!(!full.accounts.contains_key(&account_key("bob")));
    assert_eq!(full.sweep(KNOWN_FOR_MS + 9), 0);
    assert_eq!(full.sweep(KNOWN_FOR_MS + 10), 1);
    assert!(full.accounts.is_empty());
}

#[test]
fn a_full_table_drops_the_fewest_failures_first_and_never_a_running_attempt() {
    let throttles = Throttles::with_capacity(3);
    let (victim, a, b) = (
        client("192.0.2.1"),
        client("192.0.2.2"),
        client("192.0.2.3"),
    );
    for _ in 0..5 {
        throttles.reserve_client(victim, 0).unwrap().failed(0);
    }
    throttles.reserve_client(a, 10).unwrap().failed(10);
    throttles.reserve_client(b, 5).unwrap().failed(5);
    // New keys push out the ones with one failure, oldest first, never the counter of five.
    throttles
        .reserve_client(client("192.0.2.4"), 20)
        .unwrap()
        .failed(20);
    assert_eq!(entry(&throttles.clients, b), None);
    assert!(entry(&throttles.clients, a).is_some());
    throttles
        .reserve_client(client("192.0.2.5"), 30)
        .unwrap()
        .failed(30);
    assert_eq!(entry(&throttles.clients, a), None);
    assert_eq!(entry(&throttles.clients, victim).unwrap().failures.count, 5);
    // An existing key is updated without dropping anything.
    throttles.reserve_client(victim, 40).unwrap().failed(40);
    assert_eq!(throttles.sizes()[0], 3);
    // Stale keys go before anything recent, whatever their count.
    let throttles = Throttles::with_capacity(2);
    for _ in 0..5 {
        throttles.reserve_client(victim, 0).unwrap().failed(0);
    }
    throttles
        .reserve_client(a, HOUR_MS)
        .unwrap()
        .failed(HOUR_MS);
    throttles
        .reserve_client(b, HOUR_MS)
        .unwrap()
        .failed(HOUR_MS);
    assert_eq!(entry(&throttles.clients, victim), None);
    assert!(entry(&throttles.clients, a).is_some());
    // Keys with a running attempt stay; with nothing else to drop a new key waits.
    let throttles = Throttles::with_capacity(2);
    let first = throttles.reserve_client(a, 0).unwrap();
    let second = throttles.reserve_client(b, 0).unwrap();
    assert_eq!(throttles.reserve_client(victim, 0).err(), Some(1000));
    assert_eq!(throttles.register_attempt(victim, 0), None);
    first.refund();
    assert!(throttles.reserve_client(victim, 0).is_ok());
    assert!(entry(&throttles.clients, b).is_some());
    second.refund();
}

#[test]
fn a_full_table_drops_a_sixteenth_at_once() {
    let throttles = Throttles::with_capacity(32);
    for n in 0..32_i64 {
        throttles
            .reserve_client(client(&format!("192.0.2.{n}")), n)
            .unwrap()
            .failed(n);
    }
    assert_eq!(throttles.sizes()[0], 32);
    throttles
        .reserve_client(client("198.51.100.1"), 40)
        .unwrap()
        .failed(40);
    // Two of 32 went (the two oldest); the next new key needs no scan.
    assert_eq!(throttles.sizes()[0], 31);
    assert_eq!(entry(&throttles.clients, client("192.0.2.0")), None);
    assert_eq!(entry(&throttles.clients, client("192.0.2.1")), None);
    assert!(entry(&throttles.clients, client("192.0.2.2")).is_some());
    throttles
        .reserve_client(client("198.51.100.2"), 41)
        .unwrap()
        .failed(41);
    assert_eq!(throttles.sizes()[0], 32);
}

#[test]
fn a_settled_failure_without_room_is_dropped() {
    let table = Table::new(CLIENT_RULE, 1);
    let (a, b) = (client("192.0.2.1"), client("192.0.2.2"));
    table.reserve(a, 0).unwrap();
    // `b` never took a place: booking it needs room, and `a` is running.
    table.settle(b, false, Outcome::Failed, 0);
    assert_eq!(table.len(), 1);
    assert_eq!(table.lock().get(&b), None);
    table.settle(a, true, Outcome::Failed, 0);
    table.settle(b, false, Outcome::Failed, 0);
    assert_eq!(table.lock().get(&b).unwrap().failures.count, 1);
    assert_eq!(table.lock().get(&a), None);
}

#[test]
fn registrations_are_counted_per_address() {
    let throttles = Throttles::default();
    let a = client("192.0.2.1");
    for _ in 0..5 {
        assert_eq!(throttles.register_attempt(a, 0), None);
    }
    assert_eq!(throttles.register_attempt(a, 0), None);
    assert_eq!(throttles.register_attempt(a, 0), Some(MINUTE_MS));
    // A refused attempt does not count.
    assert_eq!(throttles.register_attempt(a, MINUTE_MS - 1), Some(1));
    assert_eq!(throttles.register_attempt(a, MINUTE_MS), None);
    assert_eq!(
        throttles.register_attempt(a, MINUTE_MS),
        Some(2 * MINUTE_MS)
    );
    assert_eq!(throttles.register_attempt(client("192.0.2.2"), 0), None);
    assert_eq!(throttles.sizes(), [0, 0, 2, 0, 0]);
}

#[test]
fn a_full_registration_table_makes_room_only_for_a_new_key() {
    let throttles = Throttles::with_capacity(2);
    let (a, b, c) = (
        client("192.0.2.1"),
        client("192.0.2.2"),
        client("192.0.2.3"),
    );
    for _ in 0..3 {
        assert_eq!(throttles.register_attempt(a, 0), None);
    }
    assert_eq!(throttles.register_attempt(b, 10), None);
    // Another attempt of a known key drops nothing.
    assert_eq!(throttles.register_attempt(b, 20), None);
    assert_eq!(throttles.sizes()[2], 2);
    assert!(throttles.registrations.lock().contains_key(&a));
    // A new key makes room (the one with fewer attempts goes) and the table stays bounded.
    assert_eq!(throttles.register_attempt(c, 30), None);
    assert_eq!(throttles.sizes()[2], 2);
    assert!(throttles.registrations.lock().contains_key(&a));
    assert!(!throttles.registrations.lock().contains_key(&b));
}

#[test]
fn the_sweep_drops_forgotten_keys_only() {
    let throttles = Throttles::default();
    let (a, b) = (client("192.0.2.1"), client("192.0.2.2"));
    fail_login(&throttles, a, account_key("x"), 0).unwrap();
    fail_login(&throttles, b, account_key("y"), 10).unwrap();
    assert_eq!(throttles.register_attempt(a, 0), None);
    let running = throttles.reserve_client(client("192.0.2.3"), 0).unwrap();
    throttles
        .reserve_login(b, account_key("z"), true, 10)
        .unwrap()
        .succeeded(10);
    assert_eq!(throttles.sizes(), [3, 2, 1, 1, 0]);
    assert_eq!(throttles.sweep(HOUR_MS - 1), 0);
    // An hour after their failure the address and account keys go (the running one stays),
    // the registration needs six hours, the known address 30 days.
    assert_eq!(throttles.sweep(HOUR_MS), 2);
    assert_eq!(throttles.sizes(), [2, 1, 1, 1, 0]);
    assert_eq!(throttles.sweep(HOUR_MS + 10), 2);
    assert_eq!(throttles.sizes(), [1, 0, 1, 1, 0]);
    assert_eq!(throttles.sweep(6 * HOUR_MS), 1);
    assert_eq!(throttles.sweep(KNOWN_FOR_MS + 10), 1);
    assert_eq!(throttles.sizes(), [1, 0, 0, 0, 0]);
    running.refund();
    assert_eq!(throttles.sizes(), [0, 0, 0, 0, 0]);
}

#[test]
fn reset_requests_are_counted_per_address_and_swept() {
    let throttles = Throttles::default();
    let a = client("192.0.2.1");
    for _ in 0..6 {
        assert_eq!(throttles.reset_request_attempt(a, 0), None);
    }
    // Five are free, the sixth is counted and the seventh waits a minute.
    assert_eq!(throttles.reset_request_attempt(a, 0), Some(MINUTE_MS));
    // A refused attempt does not count.
    assert_eq!(throttles.reset_request_attempt(a, MINUTE_MS - 1), Some(1));
    assert_eq!(throttles.reset_request_attempt(a, MINUTE_MS), None);
    assert_eq!(
        throttles.reset_request_attempt(a, MINUTE_MS),
        Some(2 * MINUTE_MS)
    );
    // Another address has its own count, and the other tables are untouched.
    assert_eq!(
        throttles.reset_request_attempt(client("192.0.2.2"), 0),
        None
    );
    assert_eq!(throttles.sizes(), [0, 0, 0, 0, 2]);
    assert_eq!(throttles.register_attempt(a, 0), None);
    assert_eq!(throttles.sweep(6 * HOUR_MS - 1), 0);
    // The window of six hours has passed for both reset-request keys.
    assert_eq!(throttles.sweep(7 * HOUR_MS), 3);
    assert_eq!(throttles.sizes(), [0, 0, 0, 0, 0]);
}

#[test]
fn a_full_reset_request_table_stays_bounded() {
    let throttles = Throttles::with_capacity(2);
    for address in ["192.0.2.1", "192.0.2.2", "192.0.2.3", "192.0.2.4"] {
        assert_eq!(throttles.reset_request_attempt(client(address), 0), None);
        assert!(throttles.sizes()[4] <= 2);
    }
    assert_eq!(RESET_REQUEST_RULE.free, 5);
    assert_eq!(RESET_REQUEST_RULE.base_ms, MINUTE_MS);
    assert_eq!(RESET_REQUEST_RULE.max_ms, HOUR_MS);
    assert_eq!(RESET_REQUEST_RULE.window_ms, 6 * HOUR_MS);
}

/// #305: whoever knows a login name can keep the account's count at its wait, from as many
/// addresses as it takes; an attempt from a session of the account is checked all the same.
#[test]
fn failed_logins_of_strangers_never_hold_back_a_session_of_the_account() {
    let throttles = Throttles::default();
    let owner = client("192.0.2.1");
    for n in 0..11 {
        fail_login(&throttles, client(&format!("198.51.100.{n}")), id_key(7), 0).unwrap();
    }
    // The login of the account waits ...
    assert_eq!(
        throttles.reserve_login(owner, id_key(7), true, 0).err(),
        Some(1000)
    );
    // ... the session does not, however long the strangers go on.
    throttles.reserve_in_session(owner, 7, 0).unwrap().refund();
    for n in 11..40 {
        fail_login(
            &throttles,
            client(&format!("198.51.100.{n}")),
            id_key(7),
            i64::from(n) * 900_000,
        )
        .unwrap();
    }
    let later = 39 * 900_000;
    assert_eq!(
        throttles.reserve_login(owner, id_key(7), true, later).err(),
        Some(900_000)
    );
    let attempt = throttles.reserve_in_session(owner, 7, later).unwrap();
    // A success forgets the failures of both counts and makes no address known.
    attempt.succeeded(later);
    assert_eq!(account_entry(&throttles, id_key(7)), None);
    assert_eq!(account_entry(&throttles, in_session_key(7)), None);
    assert_eq!(throttles.sizes()[3], 0);
}

/// #305, the other side: a session is no way around the account rule. It gets the free
/// failures and one more, then waits, from whatever address, known ones included, and other
/// accounts are not affected.
#[test]
fn guesses_from_a_session_are_bounded_whatever_the_address() {
    let throttles = Throttles::default();
    let home = client("192.0.2.1");
    // The address is known for the account under every key a login records.
    let mut login = throttles.reserve_login(home, id_key(7), true, 0).unwrap();
    login.remember(in_session_key(7));
    login.succeeded(0);
    for n in 0..11 {
        throttles
            .reserve_in_session(client(&format!("198.51.100.{n}")), 7, 0)
            .unwrap()
            .failed(0);
    }
    for from in [home, client("198.51.100.200")] {
        assert_eq!(throttles.reserve_in_session(from, 7, 999).err(), Some(1));
    }
    // The refused ones gave the place of their address back.
    assert_eq!(entry(&throttles.clients, home), None);
    // The failures count for the login of the account too (a stranger's address waits).
    assert_eq!(
        throttles
            .reserve_login(client("198.51.100.200"), id_key(7), true, 999)
            .err(),
        Some(1)
    );
    throttles.reserve_in_session(home, 8, 999).unwrap().refund();
    // After the wait one more is checked, and the next wait is twice as long.
    throttles
        .reserve_in_session(home, 7, 1000)
        .unwrap()
        .failed(1000);
    assert_eq!(
        throttles.reserve_in_session(home, 7, 1000).err(),
        Some(2000)
    );
    // Parallel attempts are counted while they run.
    let mut running = Vec::new();
    for n in 0..20 {
        let from = client(&format!("203.0.113.{n}"));
        running.extend(throttles.reserve_in_session(from, 9, 0).ok());
    }
    assert_eq!(running.len(), 11);
}

/// #331: strangers and a stolen session have a budget each. Eleven wrong logins do not count
/// against the session, so eleven wrong attempts from it are checked as well: 22 in the same
/// instant and not one more. A failed attempt of the session counts on both sides, so the other
/// way round there are eleven in all.
#[test]
fn logins_and_a_session_have_a_budget_each_when_the_logins_come_first() {
    let from = |n: u32| client(&format!("198.51.100.{n}"));
    let login = |throttles: &Throttles, n: u32| fail_login(throttles, from(n), id_key(7), 0);
    let session = |throttles: &Throttles, n: u32| {
        throttles
            .reserve_in_session(from(n), 7, 0)
            .map(|attempt| attempt.failed(0))
    };
    let throttles = Throttles::default();
    let logins = (0..40).filter(|n| login(&throttles, *n).is_ok()).count();
    let sessions = (40..80).filter(|n| session(&throttles, *n).is_ok()).count();
    assert_eq!((logins, sessions), (11, 11));
    let throttles = Throttles::default();
    let sessions = (0..40).filter(|n| session(&throttles, *n).is_ok()).count();
    let logins = (40..80).filter(|n| login(&throttles, *n).is_ok()).count();
    assert_eq!((sessions, logins), (11, 0));
}

/// #331: when every session of an account has ended, what they did does not hold back the next.
#[test]
fn the_failures_of_the_sessions_are_forgotten_and_nothing_else_is() {
    let throttles = Throttles::default();
    let from = |n: u32| client(&format!("198.51.100.{n}"));
    for user in [7, 8] {
        for n in 0..11 {
            throttles
                .reserve_in_session(from(n), user, 0)
                .unwrap()
                .failed(0);
        }
        assert_eq!(
            throttles.reserve_in_session(from(20), user, 0).err(),
            Some(1000)
        );
    }
    let logins = account_entry(&throttles, id_key(7));
    let address = entry(&throttles.clients, from(0));
    assert_eq!(
        (
            logins.unwrap().failures.count,
            address.unwrap().failures.count
        ),
        (11, 2)
    );
    throttles.forget_sessions(7);
    assert_eq!(account_entry(&throttles, in_session_key(7)), None);
    // The logins of the account, the addresses and the other account keep theirs.
    assert_eq!(account_entry(&throttles, id_key(7)), logins);
    assert_eq!(entry(&throttles.clients, from(0)), address);
    assert_eq!(
        throttles.reserve_in_session(from(20), 8, 0).err(),
        Some(1000)
    );
    // An attempt that is still running keeps its place and is booked when it ends.
    let running = throttles.reserve_in_session(from(21), 7, 0).unwrap();
    throttles.forget_sessions(7);
    assert_eq!(
        account_entry(&throttles, in_session_key(7)),
        Some(Entry {
            in_flight: 1,
            ..Entry::default()
        })
    );
    running.failed(5);
    assert_eq!(
        account_entry(&throttles, in_session_key(7)),
        Some(Entry {
            failures: Failures {
                count: 1,
                last_at: 5
            },
            in_flight: 0
        })
    );
    // An account without failures is no entry afterwards.
    throttles.forget_sessions(9);
    assert_eq!(account_entry(&throttles, in_session_key(9)), None);
}

/// #331: failures booked while the clock ran a year ahead cost one wait of the rule from the next
/// attempt on, not a year, and not a new wait with every attempt.
#[test]
fn a_wait_from_the_future_runs_down_from_the_next_attempt() {
    const AHEAD: i64 = 365 * 24 * HOUR_MS;
    let throttles = Throttles::default();
    let a = client("192.0.2.1");
    for _ in 0..21 {
        throttles.reserve_client(a, AHEAD).unwrap().failed(AHEAD);
    }
    assert_eq!(throttles.reserve_client(a, 0).err(), Some(1000));
    assert_eq!(throttles.reserve_client(a, 999).err(), Some(1));
    throttles.reserve_client(a, 1000).unwrap().refund();
    // The same for what is counted right away.
    for _ in 0..6 {
        assert_eq!(throttles.register_attempt(a, AHEAD), None);
    }
    assert_eq!(throttles.register_attempt(a, 0), Some(MINUTE_MS));
    assert_eq!(throttles.register_attempt(a, MINUTE_MS - 1), Some(1));
    assert_eq!(throttles.register_attempt(a, MINUTE_MS), None);
}

/// #305: a code that was not checked costs the address a failure and neither count of the
/// account, and the address rule holds for sessions too.
#[test]
fn a_blocked_attempt_from_a_session_costs_only_the_address() {
    let throttles = Throttles::default();
    let from = client("192.0.2.1");
    for _ in 0..21 {
        throttles.reserve_in_session(from, 7, 0).unwrap().blocked(0);
    }
    assert_eq!(account_entry(&throttles, id_key(7)), None);
    assert_eq!(account_entry(&throttles, in_session_key(7)), None);
    assert_eq!(throttles.reserve_in_session(from, 7, 0).err(), Some(1000));
}

/// #354: a request that ends before its password or code is checked guessed nothing, so its place is
/// given back on the address and on both counts of the account. From the check on it counts on all
/// three, so nobody gets a free guess by hanging up.
#[test]
fn a_dropped_attempt_counts_from_its_check_on() {
    let throttles = Throttles::default();
    let from = client("192.0.2.1");
    let counts = |throttles: &Throttles| {
        [
            entry(&throttles.clients, from),
            account_entry(throttles, in_session_key(7)),
            account_entry(throttles, id_key(7)),
        ]
        .map(|found| found.map(|entry| (entry.failures.count, entry.in_flight)))
    };
    let attempt = throttles
        .reserve_in_session(from, 7, 0)
        .unwrap()
        .unchecked();
    // It holds its places while it looks up, so parallel requests see it.
    assert_eq!(counts(&throttles), [Some((0, 1)), Some((0, 1)), None]);
    drop(attempt);
    assert_eq!(counts(&throttles), [None; 3]);
    let attempt = throttles
        .reserve_in_session(from, 7, 0)
        .unwrap()
        .unchecked();
    drop(attempt.checking());
    assert_eq!(counts(&throttles), [Some((1, 0)); 3]);
    // Given back is one place, not what was booked before.
    drop(
        throttles
            .reserve_in_session(from, 7, 0)
            .unwrap()
            .unchecked(),
    );
    assert_eq!(counts(&throttles), [Some((1, 0)); 3]);
    // An attempt that says nothing counts, as everywhere.
    drop(throttles.reserve_in_session(from, 7, 0).unwrap());
    assert_eq!(counts(&throttles), [Some((2, 0)); 3]);
}

/// A lookup of a token that is none.
fn guess(throttles: &Throttles, from: Bucket, now: i64) -> Result<(), i64> {
    throttles.reserve_token_lookup(from, now).map(drop)
}

/// #300: every Bearer value that parses cost a lookup, without any limit.
#[test]
fn unknown_tokens_are_counted_per_address_and_nowhere_else() {
    assert_eq!(
        TOKEN_GUESS_RULE,
        Rule {
            free: 20,
            base_ms: 1000,
            max_ms: 60_000,
            window_ms: 3_600_000,
        }
    );
    let throttles = Throttles::default();
    let a = client("192.0.2.1");
    for _ in 0..21 {
        assert_eq!(guess(&throttles, a, 0), Ok(()));
    }
    assert_eq!(guess(&throttles, a, 0), Err(1000));
    // A refused one does not count; the wait doubles with every counted one, up to a minute.
    assert_eq!(guess(&throttles, a, 999), Err(1));
    let mut now = 1000;
    for wait in [2000, 4000, 8000, 16_000, 32_000, 60_000, 60_000] {
        assert_eq!(guess(&throttles, a, now), Ok(()));
        assert_eq!(guess(&throttles, a, now), Err(wait));
        now += wait;
    }
    // Another address, and the logins and registrations of this one, are not held back.
    assert_eq!(guess(&throttles, client("192.0.2.2"), 0), Ok(()));
    assert_eq!(throttles.sizes(), [0, 0, 0, 0, 0]);
    assert_eq!(throttles.token_guess_clients(), 2);
    // The periodic sweep forgets an address an hour after its last one.
    let last = now - 60_000;
    assert_eq!(throttles.sweep(last + HOUR_MS - 1), 1);
    assert_eq!(throttles.token_guess_clients(), 1);
    assert_eq!(throttles.sweep(last + HOUR_MS), 1);
    assert_eq!(throttles.token_guess_clients(), 0);
}

#[test]
fn a_lookup_of_a_live_token_is_given_back_and_a_running_one_counts() {
    let throttles = Throttles::default();
    let a = client("192.0.2.1");
    // Any number of live tokens leaves nothing behind.
    for _ in 0..50 {
        throttles.reserve_token_lookup(a, 0).unwrap().refund();
    }
    assert_eq!(throttles.token_guess_clients(), 0);
    // Twenty-one lookups may run at once; the next one is not started.
    let running: Vec<_> = (0..21)
        .map(|_| throttles.reserve_token_lookup(a, 0).unwrap())
        .collect();
    assert_eq!(guess(&throttles, a, 0), Err(1000));
    // They were live tokens: the address is free again.
    running.into_iter().for_each(TokenLookupPlace::refund);
    assert_eq!(throttles.token_guess_clients(), 0);
    // A refund forgets nothing that was counted.
    for _ in 0..20 {
        assert_eq!(guess(&throttles, a, 0), Ok(()));
    }
    throttles.reserve_token_lookup(a, 0).unwrap().refund();
    assert_eq!(guess(&throttles, a, 0), Ok(()));
    assert_eq!(guess(&throttles, a, 0), Err(1000));
}

#[test]
fn a_full_token_guess_table_stays_bounded() {
    let throttles = Throttles::with_capacity(2);
    for address in ["192.0.2.1", "192.0.2.2", "192.0.2.3", "192.0.2.4"] {
        assert_eq!(guess(&throttles, client(address), 0), Ok(()));
        assert!(throttles.token_guess_clients() <= 2);
    }
}

/// A question to the provider that gets no verdict.
fn unjudged(throttles: &Throttles, from: Bucket, now: i64) -> Result<(), i64> {
    throttles
        .reserve_provider(from, now)
        .map(|call| call.failed(now))
}

/// #448: what the provider did not judge has a count of its own.
#[test]
fn calls_without_a_verdict_are_counted_per_address_and_nowhere_else() {
    assert_eq!(
        PROVIDER_RULE,
        Rule {
            free: 20,
            base_ms: 1000,
            max_ms: 60_000,
            window_ms: 3_600_000,
        }
    );
    let throttles = Throttles::default();
    let a = client("192.0.2.1");
    for _ in 0..21 {
        assert_eq!(unjudged(&throttles, a, 0), Ok(()));
    }
    assert_eq!(unjudged(&throttles, a, 0), Err(1000));
    assert_eq!(unjudged(&throttles, a, 999), Err(1));
    assert_eq!(unjudged(&throttles, a, 1000), Ok(()));
    assert_eq!(unjudged(&throttles, a, 1000), Err(2000));
    assert_eq!(unjudged(&throttles, client("192.0.2.2"), 0), Ok(()));
    assert_eq!(throttles.sizes(), [0, 0, 0, 0, 0]);
    assert_eq!(throttles.provider_clients(), 2);
    assert_eq!(throttles.sweep(HOUR_MS), 1);
    assert_eq!(throttles.sweep(1000 + HOUR_MS), 1);
    assert_eq!(throttles.provider_clients(), 0);
}

#[test]
fn a_verdict_ends_the_count_of_the_calls_and_a_hang_up_does_not() {
    let throttles = Throttles::default();
    let a = client("192.0.2.1");
    // Any number of calls that are judged leaves nothing behind.
    for _ in 0..50 {
        throttles.reserve_provider(a, 0).unwrap().judged();
    }
    assert_eq!(throttles.provider_clients(), 0);
    // One that is dropped counts, one that was never made does not, and forgets nothing.
    for _ in 0..20 {
        drop(throttles.reserve_provider(a, 0).unwrap());
    }
    throttles.reserve_provider(a, 0).unwrap().refund();
    let last = throttles.reserve_provider(a, 0).unwrap();
    // Those that are running count too.
    assert_eq!(unjudged(&throttles, a, 0), Err(1000));
    last.judged();
    assert_eq!(throttles.provider_clients(), 0);
    // A call counts from when it failed, not from when it began.
    for _ in 0..20 {
        assert_eq!(unjudged(&throttles, a, 0), Ok(()));
    }
    throttles.reserve_provider(a, 0).unwrap().failed(5000);
    assert_eq!(unjudged(&throttles, a, 5000), Err(1000));
}

/// #373: what no key can open is tried six times, then after a wait that doubles up to a minute, for
/// each account on its own.
#[test]
fn what_no_key_opens_is_held_back_per_account() {
    let throttles = Throttles::default();
    let code = 1;
    let others = [2, 3];
    for _ in 0..5 {
        throttles.unopened(code, 1000);
        assert_eq!(throttles.unopened_wait(code, 1000), None);
    }
    let mut now = 1000;
    for wait in [1, 2, 4, 8, 16, 32, 60, 60] {
        throttles.unopened(code, now);
        assert_eq!(throttles.unopened_wait(code, now), Some(wait * 1000));
        now += wait * 1000;
        assert_eq!(throttles.unopened_wait(code, now - 1), Some(1));
        assert_eq!(throttles.unopened_wait(code, now), None);
    }
    for other in others {
        assert_eq!(throttles.unopened_wait(other, now), None);
    }
    // No place in the tables of the passwords and codes, which others share.
    assert_eq!(throttles.sizes(), [0; 5]);
    // A new secret that opens ends it for the codes of that account only.
    throttles.unopened(code, now);
    for key in others {
        for _ in 0..6 {
            throttles.unopened(key, now);
        }
    }
    throttles.forget_unopened(1);
    assert_eq!(throttles.unopened_wait(code, now), None);
    for other in others {
        assert_eq!(throttles.unopened_wait(other, now), Some(1000));
    }
    // An hour later both are forgotten.
    assert_eq!(throttles.sweep(now + HOUR_MS - 1), 0);
    assert_eq!(throttles.sweep(now + HOUR_MS), 2);
}

/// #331 for this table: a failure from before the clock was set back does not hold for ever.
#[test]
fn a_clock_that_was_set_back_does_not_prolong_the_wait_for_a_key() {
    let throttles = Throttles::default();
    let code = 1;
    for _ in 0..6 {
        throttles.unopened(code, HOUR_MS / 2);
    }
    assert_eq!(throttles.unopened_wait(code, 0), Some(1000));
    assert_eq!(throttles.unopened_wait(code, 999), Some(1));
    assert_eq!(throttles.unopened_wait(code, 1000), None);
}

/// #395: every start of an enrolment counts at once, for its account only, and with the sessions of the
/// account the count goes.
#[test]
fn starts_of_an_enrolment_are_held_back_per_account() {
    let throttles = Throttles::default();
    for _ in 0..6 {
        assert_eq!(throttles.enrolment_attempt(1, 0), None);
    }
    let mut now = 0;
    for wait in [1, 2, 4, 8, 16, 32, 60, 60] {
        assert_eq!(throttles.enrolment_attempt(1, now), Some(wait * 1000));
        now += wait * 1000;
        assert_eq!(throttles.enrolment_attempt(1, now - 1), Some(1));
        assert_eq!(throttles.enrolment_attempt(1, now), None);
    }
    // Nobody else and nothing else is held back by it.
    assert_eq!(throttles.enrolment_attempt(2, now), None);
    assert_eq!(throttles.unopened_wait(1, now), None);
    assert_eq!(throttles.sizes(), [0; 5]);
    throttles.forget_unopened(1);
    assert_eq!(throttles.enrolment_attempt(1, now), Some(MINUTE_MS));
    // The owner who ended every session does not wait for what a thief started.
    throttles.forget_sessions(1);
    assert_eq!(throttles.enrolment_attempt(1, now), None);
    assert_eq!(throttles.sweep(now + HOUR_MS - 1), 0);
    assert_eq!(throttles.sweep(now + HOUR_MS), 2);
}

/// ADR 0045: a deletion takes what is counted and known for the account, under all its names, and nothing of
/// anybody else.
#[test]
fn a_deleted_account_is_forgotten() {
    let throttles = Throttles::default();
    throttles.unopened(7, 0);
    for user in [7, 8] {
        for _ in 0..6 {
            assert_eq!(throttles.export_attempt(user, 0), None);
            assert_eq!(throttles.enrolment_attempt(user, 0), None);
        }
        assert_eq!(throttles.export_attempt(user, 0), Some(MINUTE_MS));
    }
    {
        let mut known = throttles.known.lock().unwrap();
        for key in [
            account_key("alice"),
            account_key("alice@example.org"),
            id_key(7),
            account_key("bob"),
            id_key(8),
        ] {
            let _none = known.accounts.insert(
                key,
                [1, 2]
                    .map(|host| (Bucket::of(IpAddr::from([192, 0, 2, host])), 0))
                    .into(),
            );
            known.pairs += 2;
        }
    }
    for key in ["alice", "alice@example.org", "bob"].map(account_key) {
        throttles.accounts.settle(key, false, Outcome::Failed, 0);
    }
    throttles.forget_account(7, "alice", Some("alice@example.org"));
    assert_eq!(throttles.sizes(), [0, 1, 0, 4, 0]);
    assert!(account_entry(&throttles, account_key("bob")).is_some());
    assert_eq!(throttles.export_attempt(7, 0), None);
    assert_eq!(throttles.enrolment_attempt(7, 0), None);
    assert_eq!(throttles.export_attempt(8, 0), Some(MINUTE_MS));
    assert!(throttles.enrolment_attempt(8, 0).is_some());
    // An account without an address, and one nobody knows.
    throttles.forget_account(8, "bob", None);
    throttles.forget_account(9, "carol", None);
    assert_eq!(throttles.sizes(), [0, 0, 0, 0, 0]);
}

/// Six copies, then waits that grow from a minute to an hour.
#[test]
fn copies_of_an_account_are_held_back() {
    let throttles = Throttles::default();
    let mut now = 0;
    for _ in 0..6 {
        assert_eq!(throttles.export_attempt(1, now), None);
    }
    for minutes in [1, 2, 4, 8, 16, 32, 60, 60] {
        assert_eq!(throttles.export_attempt(1, now), Some(minutes * MINUTE_MS));
        now += minutes * MINUTE_MS;
        assert_eq!(throttles.export_attempt(1, now), None);
    }
    assert_eq!(throttles.sweep(now + 6 * HOUR_MS - 1), 0);
    assert_eq!(throttles.sweep(now + 6 * HOUR_MS), 1);
}

/// Three last mails to an address in a day, however it is written, and none to it because of another.
#[test]
fn last_mails_are_held_back_per_address() {
    let throttles = Throttles::default();
    for now in [0, 1, 2] {
        assert_eq!(throttles.farewell_attempt("alice@example.org", now), None);
    }
    let day = 24 * HOUR_MS;
    assert_eq!(
        throttles.farewell_attempt("alice@example.org", 2),
        Some(day)
    );
    assert_eq!(
        throttles.farewell_attempt("alice@example.org", 1 + day),
        Some(1)
    );
    assert_eq!(throttles.farewell_attempt("bob@example.org", 2), None);
    assert_eq!(
        throttles.farewell_attempt("alice@example.org", 2 + day),
        None
    );
    // Each is forgotten a day after its last mail: the one to bob was at 2, the one to alice a day later.
    assert_eq!(throttles.sweep(1 + day), 0);
    assert_eq!(throttles.sweep(2 + day), 1);
    assert_eq!(throttles.sweep(1 + 2 * day), 0);
    assert_eq!(throttles.sweep(2 + 2 * day), 1);
}

/// #438: a login that was still running when the account was deleted wrote its address under the old names
/// afterwards, for whoever takes them next.
#[test]
fn a_login_that_outlives_its_account_makes_no_address_known() {
    let throttles = Throttles::default();
    let from = client("198.51.100.7");
    let key = account_key("alice");
    let login = |throttles: &Throttles| {
        let mut login = throttles.reserve_login(from, key, true, 0).unwrap();
        login.remember(id_key(7));
        login.succeeded(1);
    };
    let running = throttles.reserve_login(from, key, true, 0).unwrap();
    throttles.forget_account(7, "alice", None);
    running.succeeded(1);
    assert!(!throttles.is_known(key, from, 2));
    assert_eq!(throttles.sizes()[3], 0);
    // One that began afterwards is a login of whoever has the name now.
    login(&throttles);
    assert!(throttles.is_known(key, from, 2));
    // One that ended before the deletion is forgotten by it.
    throttles.forget_account(7, "alice", None);
    assert!(!throttles.is_known(key, from, 2));
}
