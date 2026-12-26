//! Property tests of the local-account building blocks (A-03): login names, e-mail addresses,
//! the password policy, the login throttle and the client address behind trusted proxies.

#![expect(
    clippy::arithmetic_side_effects,
    reason = "test code: the generated inputs are bounded so the sums cannot overflow"
)]

use std::net::IpAddr;

use proptest::prelude::*;
use stuffcloud_core::account::{
    Email, Identifier, Login, MAX_LOGIN_LEN, MIN_LOGIN_LEN, PasswordContext, PasswordPolicy,
    PasswordProblem, PasswordWeakness, normalize_identifier, normalize_password,
};
use stuffcloud_core::client_ip::{Bucket, ProxyList, client_address, is_internal, unlisted_proxy};
use stuffcloud_core::throttle::{Failures, Pace, Rule};

const RULE: Rule = Rule {
    free: 5,
    base_ms: 1000,
    max_ms: 900_000,
    window_ms: 3_600_000,
};

fn ip() -> impl Strategy<Value = IpAddr> {
    prop_oneof![
        any::<[u8; 4]>().prop_map(IpAddr::from),
        any::<[u8; 16]>().prop_map(IpAddr::from),
    ]
}

proptest! {
    #[test]
    fn an_accepted_login_is_its_own_canonical_form(text in "[a-z0-9._A-Z@ -]{0,40}") {
        if let Ok(login) = Login::parse(&text) {
            prop_assert_eq!(login.as_str(), text.as_str());
            prop_assert!((MIN_LOGIN_LEN..=MAX_LOGIN_LEN).contains(&text.len()));
            prop_assert!(text.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b".-_".contains(&b)));
            prop_assert_eq!(Login::parse(login.as_str()).unwrap(), login);
        }
    }

    #[test]
    fn e_mail_parsing_is_case_insensitive_and_idempotent(
        local in "[a-zA-Z0-9.+_-]{1,20}",
        domain in "[a-zA-Z0-9-]{1,10}(\\.[a-zA-Z0-9-]{1,10}){1,3}",
    ) {
        let text = format!("{local}@{domain}");
        match Email::parse(&text) {
            Ok(email) => {
                prop_assert_eq!(email.as_str(), text.to_ascii_lowercase());
                prop_assert_eq!(Email::parse(email.as_str()).unwrap(), email.clone());
                prop_assert_eq!(Email::parse(&text.to_ascii_uppercase()).unwrap(), email);
            }
            Err(_) => prop_assert!(Email::parse(&text.to_ascii_lowercase()).is_err()),
        }
    }

    #[test]
    fn identifiers_ignore_case_and_surrounding_space(text in "[ \t]{0,2}[a-zA-Z0-9.@_-]{0,30}[ \t]{0,2}") {
        prop_assert_eq!(Identifier::from_input(&text), Identifier::from_input(&normalize_identifier(&text)));
        prop_assert_eq!(normalize_identifier(&normalize_identifier(&text)), normalize_identifier(&text));
    }

    #[test]
    fn the_policy_counts_characters_after_nfkc(password in "\\PC{0,40}", min in 8_usize..=20) {
        let policy = PasswordPolicy::new(min).unwrap();
        let context = PasswordContext { login: "someone", email: None };
        let problems = policy.check(&password, &context, None);
        let length = normalize_password(&password).chars().count();
        let short = problems.iter().any(|p| matches!(p, PasswordProblem::TooShort { .. }));
        prop_assert_eq!(short, length < min);
        prop_assert!(!problems.contains(&PasswordProblem::Breached));
        prop_assert!(policy.check(&password, &context, Some(PasswordWeakness::Listed)).contains(&PasswordProblem::Breached));
        prop_assert_eq!(normalize_password(&normalize_password(&password)), normalize_password(&password));
    }

    #[test]
    fn the_throttle_never_waits_longer_than_its_maximum(
        failures in 0_u32..200,
        last_at in 0_i64..1_000_000_000,
        // A clock that was corrected backwards is part of it (#331).
        later in -10_000_000_i64..10_000_000,
    ) {
        let state = Failures { count: failures, last_at };
        let now = last_at + later;
        if let Some(wait) = RULE.wait(state, now) {
            prop_assert!(wait > 0 && wait <= RULE.delay_ms(failures));
            prop_assert!(wait <= RULE.max_ms);
            prop_assert!(failures > RULE.free);
        }
        let next = RULE.fail(state, now);
        prop_assert_eq!(next.last_at, now);
        prop_assert!(next.count >= 1);
        prop_assert!(RULE.delay_ms(failures) <= RULE.delay_ms(failures.saturating_add(1)));
        // A failure never shortens the wait.
        let before = RULE.wait(state, now).unwrap_or(0);
        let after = RULE.wait(next, now).unwrap_or(0);
        prop_assert!(after >= before);
    }

    #[test]
    fn parallel_attempts_get_exactly_the_free_failures_plus_one_check(
        steps in proptest::collection::vec(any::<bool>(), 0..120),
    ) {
        // `true`: an attempt arrives; `false`: a running one fails. The clock stands still, as
        // it does for a burst of requests. However they interleave, the key gets at most
        // `free + 1` checks, and exactly that many once one attempt had to wait.
        let now = 5_000_000;
        let mut failures = Failures::default();
        let (mut in_flight, mut checked, mut refused) = (0_u32, 0_u32, false);
        for arrives in steps {
            if arrives {
                match RULE.wait_in_flight(failures, in_flight, now) {
                    None => {
                        in_flight += 1;
                        checked += 1;
                    }
                    Some(wait) => {
                        prop_assert!(wait > 0 && wait <= RULE.max_ms);
                        refused = true;
                    }
                }
            } else if in_flight > 0 {
                in_flight -= 1;
                failures = RULE.fail(failures, now);
            }
            prop_assert!(checked <= RULE.free + 1);
            if refused {
                prop_assert_eq!(checked, RULE.free + 1);
            }
        }
    }

    /// #544: however requests and pieces of work follow each other, an account never gets more than the burst, the sustained rate, and
    /// once the largest work that can run at a time. The overdraft does not come again with each new work.
    #[test]
    fn work_that_overdraws_a_pace_is_made_up_for(
        steps in proptest::collection::vec((0_i64..400, 0_u8..3, 1_i64..=20), 1..300),
    ) {
        const AT_ONCE: usize = 3;
        const LARGEST: i64 = 20;
        let pace = Pace { interval_ms: 100, burst: 5, overdraft: 60 };
        let (start, mut now, mut tat, mut taken) = (1_000_000, 1_000_000, 0, 0);
        let mut running: Vec<i64> = Vec::new();
        for (step, kind, size) in steps {
            now += step;
            match (kind, pace.admit(tat, now)) {
                (0, Ok(next)) => {
                    tat = next;
                    taken += 1;
                }
                // It begins, and nothing of it is counted yet.
                (1, Ok(_)) if running.len() < AT_ONCE => running.push(LARGEST),
                (2, _) => if let Some(left) = running.pop() {
                    let part = left.min(size);
                    tat = pace.charge(tat, now, part);
                    taken += part;
                    if left > part {
                        running.insert(0, left - part);
                    }
                },
                (_, Ok(_)) => {}
                (_, Err(wait)) => {
                    prop_assert!(wait > 0 && wait <= pace.interval_ms * (1 + pace.overdraft));
                    prop_assert!(pace.admit(tat, now + wait - 1).is_err());
                    prop_assert!(pace.admit(tat, now + wait).is_ok());
                }
            }
            prop_assert!(taken <= pace.burst + pace.overdraft + (now - start) / pace.interval_ms);
        }
    }

    #[test]
    fn an_untrusted_peer_cannot_choose_its_address(peer in ip(), header in "[0-9a-f.:, ]{0,60}") {
        let proxies = ProxyList::parse("192.0.2.0/24").unwrap();
        let client = client_address(peer, &[header.as_bytes()], &proxies);
        if !proxies.contains(peer) {
            prop_assert_eq!(Bucket::of(client), Bucket::of(peer));
        }
    }

    /// #146, #307, #327: without a list exactly the local peers are suspected; with one, a peer off
    /// it exactly when it forwards; a listed peer exactly when the first unlisted hop from the
    /// right is missing, broken, or followed by further hops.
    #[test]
    fn the_unlisted_proxies_are_the_peers_that_name_no_client(
        peer in ip(),
        listed in proptest::collection::vec(ip(), 0..3),
        peer_is_listed in any::<bool>(),
        // `None`: an entry that is no address; the number picks a listed proxy or the address.
        hops in proptest::collection::vec(proptest::option::weighted(0.9, (ip(), 0..4_usize)), 0..5),
        forwarded in any::<bool>(),
    ) {
        let mut listed = listed;
        if peer_is_listed {
            listed.push(peer);
        }
        let text = listed.iter().map(ToString::to_string).collect::<Vec<_>>().join(", ");
        let proxies = ProxyList::parse(&text).unwrap();
        let hops: Vec<Option<IpAddr>> = hops
            .into_iter()
            .map(|hop| hop.map(|(address, pick)| listed.get(pick).copied().unwrap_or(address)))
            .collect();
        let fields: Vec<String> = hops
            .iter()
            .map(|hop| hop.map_or_else(|| "unknown".to_owned(), |address| address.to_string()))
            .collect();
        let fields: Vec<&[u8]> = fields.iter().map(String::as_bytes).collect();
        let forwarding = forwarded || !fields.is_empty();
        let unlisted = unlisted_proxy(peer, &fields, &proxies, forwarding);
        if proxies.is_empty() {
            prop_assert_eq!(unlisted, is_internal(peer));
        } else if !proxies.contains(peer) {
            prop_assert_eq!(unlisted, forwarding);
        } else {
            let from_the_right = hops
                .iter()
                .rposition(|hop| hop.is_none_or(|address| !proxies.contains(address)));
            let names_a_client = from_the_right == Some(0) && hops.first().is_some_and(Option::is_some);
            prop_assert_eq!(unlisted, !names_a_client);
        }
        // One field with commas says the same as one field per hop.
        if !fields.is_empty() {
            let joined = fields.join(&b", "[..]);
            prop_assert_eq!(unlisted_proxy(peer, &[&joined], &proxies, forwarding), unlisted);
        }
        // Whoever is not suspected behind a list is no listed proxy.
        if !proxies.is_empty() && !unlisted {
            prop_assert!(!proxies.contains(client_address(peer, &fields, &proxies)));
        }
    }

    #[test]
    fn behind_a_proxy_the_client_comes_from_the_header_or_is_the_proxy(
        entries in proptest::collection::vec(ip(), 0..5),
    ) {
        let proxies = ProxyList::parse("192.0.2.0/24, 2001:db8::/32").unwrap();
        let proxy: IpAddr = "192.0.2.1".parse().unwrap();
        let header = entries.iter().map(ToString::to_string).collect::<Vec<_>>().join(", ");
        let client = client_address(proxy, &[header.as_bytes()], &proxies);
        let candidates: Vec<Bucket> = entries.iter().copied().chain([proxy]).map(Bucket::of).collect();
        prop_assert!(candidates.contains(&Bucket::of(client)));
        // The first untrusted entry from the right wins.
        if let Some(expected) = entries.iter().rev().find(|address| !proxies.contains(**address)) {
            prop_assert_eq!(Bucket::of(client), Bucket::of(*expected));
        }
    }
}
