//! Property tests for sites without an account (#54, ADR 0083): their end, and who counts as somebody in the local network.

use std::net::{IpAddr, SocketAddr};

use proptest::prelude::*;
use stuffcloud_core::anonymous_sites::AnonymousSites;
use stuffcloud_core::client_ip::{
    Block, LocalAddresses, ProxyList, canonical, client_address, forwarded_names_local_only,
    is_internal, names_local_only, on_local_network,
};
use stuffcloud_core::lifetime::{End, Lifetime, LifetimeError, Lifetimes, Preset};
use stuffcloud_core::local_networks::local_addresses;

const DAY: i64 = 86_400_000;
const NOW: i64 = 1_800_000_000_000;

/// So many days after `start`.
fn after(start: i64, days: u32) -> i64 {
    start.saturating_add(i64::from(days).saturating_mul(DAY))
}

/// What an admin named, as the app reads it, and the same as blocks.
fn networks() -> impl Strategy<Value = (LocalAddresses, Vec<Block>)> {
    let known = vec![
        "198.51.0.0/16",
        "198.51.100.0/24",
        "100.64.0.0/10",
        "2001:db8:12::/48",
    ];
    prop::sample::subsequence(known, 0..4).prop_map(|texts| {
        let texts: Vec<String> = texts.into_iter().map(str::to_owned).collect();
        let blocks = texts
            .iter()
            .filter_map(|text| Block::parse(text).ok())
            .collect();
        (local_addresses(&texts), blocks)
    })
}

/// Whether an address is local with these networks, said a second time.
fn is_local(address: IpAddr, blocks: &[Block]) -> bool {
    let shared = Block::parse("100.64.0.0/10").is_ok_and(|shared| shared.contains(address));
    let private = is_internal(address) && !shared;
    private || blocks.iter().any(|block| block.contains(address))
}

fn preset() -> impl Strategy<Value = Preset> {
    prop::sample::select(Preset::ALL.to_vec())
}

fn lifetime() -> impl Strategy<Value = Option<Lifetime>> {
    prop_oneof![
        Just(None),
        preset().prop_map(|preset| Some(Lifetime::Preset(preset))),
        (-400 * DAY..4000 * DAY).prop_map(|ahead| Some(Lifetime::Until(NOW.saturating_add(ahead)))),
        any::<i64>().prop_map(|at| Some(Lifetime::Until(at))),
    ]
}

fn address() -> impl Strategy<Value = IpAddr> {
    prop_oneof![
        any::<[u8; 4]>().prop_map(IpAddr::from),
        any::<[u8; 16]>().prop_map(IpAddr::from),
        any::<[u8; 2]>().prop_map(|[a, b]| IpAddr::from([192, 168, a, b])),
        any::<[u8; 2]>().prop_map(|[a, b]| IpAddr::from([198, 51, a, b])),
    ]
}

proptest! {
    /// Whatever is asked for, and whatever the settings are: the site ends, in the future, and in time.
    #[test]
    fn a_site_without_an_account_always_ends(
        asked in lifetime(),
        default_lifetime in preset(),
        max_days in 1_u32..=365,
        account_days in 30_u32..=3650,
        published in prop::option::of(0_i64..400 * DAY),
    ) {
        let settings = AnonymousSites { max_days, ..AnonymousSites::default() };
        let lifetimes = Lifetimes { default_lifetime, max_days: account_days, ..Lifetimes::default() };
        let first = published.map(|ago| NOW.saturating_sub(ago));
        let latest = after(first.unwrap_or(NOW), max_days.min(account_days));
        match settings.end(&lifetimes, asked, first, NOW) {
            Ok(End::At(at)) => {
                prop_assert!(at > NOW && at <= latest);
                if let Some(Lifetime::Until(wanted)) = asked {
                    prop_assert_eq!(at, wanted);
                }
            }
            Ok(End::Never) => prop_assert!(false, "a permanent site without an account"),
            Err(LifetimeError::NeedsAccount) => {
                prop_assert_eq!(asked, Some(Lifetime::Preset(Preset::Permanent)));
            }
            Err(LifetimeError::Passed) => {
                prop_assert!(matches!(asked, Some(Lifetime::Until(at)) if at <= NOW));
            }
            Err(LifetimeError::TooLateWithoutAccount(days)) => {
                prop_assert_eq!(days, max_days.min(account_days));
                // Without a choice only a site that has had all of its time is refused.
                prop_assert!(asked.is_some() || latest <= NOW);
            }
            Err(LifetimeError::TooLate(_)) => prop_assert!(false, "that is the rule for accounts"),
        }
    }

    /// However often a new end is chosen, the site is over when its time is.
    #[test]
    fn new_ends_never_add_up(steps in prop::collection::vec((lifetime(), 0_i64..5 * DAY), 1..40), max_days in 1_u32..=30) {
        let settings = AnonymousSites { max_days, ..AnonymousSites::default() };
        let mut now = NOW;
        for (asked, later) in steps {
            now = now.saturating_add(later);
            if let Ok(end) = settings.end(&Lifetimes::default(), asked, Some(NOW), now) {
                prop_assert!(end.millis().is_some_and(|at| at <= after(NOW, max_days)));
            }
        }
    }

    /// A header names local clients only when each one is, however it is written, and nothing in front of a stranger makes one local.
    #[test]
    fn every_name_has_to_be_local(
        names in prop::collection::vec((address(), any::<bool>()), 1..5),
        junk in ".{0,20}",
        (networks, blocks) in networks(),
    ) {
        let local = names.iter().all(|(name, _)| is_local(*name, &blocks));
        let texts: Vec<String> = names
            .iter()
            .map(|(name, port)| if *port { SocketAddr::new(*name, 4711).to_string() } else { name.to_string() })
            .collect();
        let pairs = texts.iter().map(|text| format!("for=\"{text}\";proto=https")).collect::<Vec<_>>().join(", ");
        prop_assert_eq!(names_local_only(texts.join(", ").as_bytes(), &networks), local);
        prop_assert_eq!(forwarded_names_local_only(pairs.as_bytes(), &networks), local);
        let (behind, forwarded) = (format!("{junk}, 203.0.113.9"), format!("{junk}, for=203.0.113.9"));
        prop_assert!(!names_local_only(behind.as_bytes(), &networks));
        prop_assert!(!forwarded_names_local_only(forwarded.as_bytes(), &networks));
    }

    /// Whatever text is taken as a network has no more addresses than one site, unless none of them is on the internet.
    #[test]
    fn no_network_is_the_internet(first in address(), prefix in 0_u8..=128) {
        let text = format!("{first}/{prefix}");
        let named = local_addresses(std::slice::from_ref(&text));
        if named == LocalAddresses::default() {
            return Ok(());
        }
        let narrow = if first.is_ipv4() { prefix >= 16 } else { prefix >= 48 };
        prop_assert!(narrow || is_internal(first), "{}", text);
        // It is written as the whole network, and has its own address.
        prop_assert!(on_local_network(first, &[], &ProxyList::default(), false, &named));
        prop_assert_eq!(canonical(first), first);
    }

    /// Nobody from the internet counts as local, and a header only ever takes the right away.
    #[test]
    fn a_header_makes_nobody_local(
        peer in address(),
        hops in prop::collection::vec(address(), 0..4),
        listed in any::<bool>(),
        (networks, blocks) in networks(),
    ) {
        let field = hops.iter().map(ToString::to_string).collect::<Vec<_>>().join(", ");
        let fields: Vec<&[u8]> = if hops.is_empty() { Vec::new() } else { vec![field.as_bytes()] };
        let trusted = ProxyList::parse("192.0.2.10").unwrap();
        for list in [ProxyList::default(), trusted.clone()] {
            if on_local_network(peer, &fields, &list, !hops.is_empty(), &networks) {
                prop_assert!(hops.is_empty(), "nobody on the list forwarded this");
                prop_assert!(is_local(peer, &blocks));
            }
        }
        let proxy: IpAddr = "192.0.2.10".parse().unwrap();
        let from = if listed { proxy } else { peer };
        if on_local_network(from, &fields, &trusted, true, &networks) {
            prop_assert_eq!(from, proxy);
            prop_assert_eq!(hops.len(), 1);
            let client = client_address(from, &fields, &trusted);
            prop_assert!(is_local(client, &blocks));
        }
    }
}
