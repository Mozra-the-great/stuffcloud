//! Property tests of zones (H-02): domains, site bases, derived names and the stored form.

use std::fmt::Write as _;

use proptest::prelude::*;
use stuffcloud_core::Subdomain;
use stuffcloud_core::body::{Writable, canonical, parse_writable};
use stuffcloud_core::held_name::{HeldNameQuery, MAX_AFTER_LEN};
use stuffcloud_core::lifetime::{Lifetime, Preset};
use stuffcloud_core::list_query::MAX_PAGE;
use stuffcloud_core::path::MAX_PATH_BYTES;
use stuffcloud_core::session::Role;
use stuffcloud_core::settings::ReservedNames;
use stuffcloud_core::site_request::{FileQuery, TextQuery};
use stuffcloud_core::zone::{
    Domain, MAX_DOMAIN_LEN, MAX_SITE_BASE_LEN, ReservedBy, Zone, derived_names, held_until,
    label_towards, name_hold, reserved_by, site_address, site_base,
};

fn label() -> impl Strategy<Value = String> {
    prop_oneof!["[a-z][a-z0-9]{0,8}", "[a-z0-9]{1,2}-[a-z0-9]{1,8}"]
        .prop_filter("no encoded shape", |label| label.get(2..4) != Some("--"))
}

fn domain() -> impl Strategy<Value = Domain> {
    (prop::collection::vec(label(), 1..4), "[a-z]{2,6}")
        .prop_filter_map("a domain", |(labels, last)| {
            Domain::parse(&format!("{}.{last}", labels.join("."))).ok()
        })
}

fn name() -> impl Strategy<Value = String> {
    "[a-z][a-z0-9]{3,12}".prop_filter("a site name", |name| Subdomain::parse(name).is_ok())
}

fn zone() -> impl Strategy<Value = Zone> {
    (
        prop::option::of(label()),
        any::<[bool; 4]>(),
        prop::sample::subsequence(Role::ALL.to_vec(), 0..=3).prop_shuffle(),
        prop::option::of(prop::collection::hash_set("[a-z]{3,8}", 0..5)),
        prop::collection::hash_set(name(), 0..5),
        prop::option::of("[a-z0-9][a-z0-9_-]{0,20}"),
    )
        .prop_map(
            |(sub_level, flags, hosting_roles, accounts, names, dns_provider)| Zone {
                sub_level,
                enabled: flags[0],
                hosting_roles,
                hosting_accounts: accounts.map(|logins| logins.into_iter().collect()),
                anonymous_hosting: flags[1],
                public_sites: flags[2],
                reserved_names: names.into_iter().collect(),
                interstitial: flags[3],
                dns_provider,
            },
        )
}

proptest! {
    /// Whatever is sent, an accepted domain is one that a site name fits in front of, and it reads back.
    #[test]
    fn an_accepted_domain_keeps_the_rules(text in "[a-zA-Z0-9.*: \u{e4}-]{0,200}") {
        if let Ok(domain) = Domain::parse(&text) {
            prop_assert_eq!(domain.as_str(), &text);
            prop_assert!(text.len() <= MAX_SITE_BASE_LEN);
            prop_assert!(text.split('.').count() >= 2);
            for label in text.split('.') {
                prop_assert!((1..=63).contains(&label.len()));
                prop_assert!(!label.starts_with('-') && !label.ends_with('-'));
                prop_assert!(label.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-'));
            }
            // Never an IP address.
            prop_assert!(text.parse::<std::net::IpAddr>().is_err());
        }
    }

    #[test]
    fn an_ip_address_is_no_domain(address in any::<std::net::IpAddr>()) {
        prop_assert!(Domain::parse(&address.to_string()).is_err());
    }

    /// Every site of a zone lies directly below its base and nowhere else.
    #[test]
    fn a_site_lies_directly_below_its_base(
        domain in domain(), sub_level in prop::option::of(label()), name in name(),
    ) {
        let base = site_base(&domain, sub_level.as_deref());
        let address = site_address(&name, &base);
        prop_assert_eq!(label_towards(&base, &address), Some(name.as_str()));
        prop_assert_eq!(label_towards(&base, &base), None);
        prop_assert_eq!(label_towards(&address, &base), None);
        prop_assert!(address.len() <= MAX_DOMAIN_LEN);
    }

    /// Two different zones have the same base only when one has the sub-level that the other has in
    /// its domain.
    #[test]
    fn a_base_belongs_to_one_zone(
        domain in domain(), sub_level in label(), other in label(),
    ) {
        let base = site_base(&domain, Some(&sub_level));
        prop_assert_eq!(site_base(&Domain::parse(&base).unwrap(), None), base.clone());
        if other != sub_level {
            prop_assert_ne!(site_base(&domain, Some(&other)), base);
        }
    }

    /// The rule the derived names are for: with a name that no layer reserves, a site is never the app
    /// address, never the base of another zone, and never a parent of one of them.
    #[test]
    fn a_free_name_is_in_nobodys_way(
        domain in domain(),
        app_labels in prop::collection::vec(label(), 0..3),
        former_labels in prop::collection::vec(label(), 0..3),
        other_labels in prop::collection::vec(label(), 0..3),
        name in name(),
        take_from in 0..4_usize,
    ) {
        let base = domain.as_str();
        let below = |labels: &[String]| {
            labels.iter().cloned().chain([base.to_owned()]).collect::<Vec<_>>().join(".")
        };
        let (app, other) = (below(&app_labels), below(&other_labels));
        let former = below(&former_labels);
        // Aim at the labels in use as well as at random ones.
        let name = match take_from {
            0 => app_labels.last().cloned().unwrap_or(name),
            1 => other_labels.last().cloned().unwrap_or(name),
            2 => former_labels.last().cloned().unwrap_or(name),
            _ => name,
        };
        let Ok(name) = Subdomain::parse(&name) else { return Ok(()) };
        let derived = derived_names(base, &app, [former.as_str()], [base, other.as_str()]);
        let layer = reserved_by(&name, &ReservedNames::default(), &Zone::default(), &derived);
        let site = site_address(name.as_str(), base);
        let in_the_way = [&app, &former, &other]
            .into_iter()
            .any(|address| *address == site || address.ends_with(&format!(".{site}")));
        prop_assert_eq!(layer, in_the_way.then_some(ReservedBy::Derived));
    }

    /// Whatever a client sends, an accepted query of the held names is within the bounds, and a query
    /// that is written out reads back.
    #[test]
    fn the_query_of_held_names_is_bounded(
        text in "(after|limit|x)?=?[a-z0-9%+&=-]{0,80}",
        after in "[a-z0-9-]{1,63}",
        limit in 1..=MAX_PAGE,
    ) {
        if let Ok(query) = HeldNameQuery::parse(Some(&text)) {
            prop_assert!((1..=MAX_PAGE).contains(&query.limit));
            prop_assert!(query.after.is_none_or(|after| after.len() <= MAX_AFTER_LEN));
        }
        let written = format!("limit={limit}&after={after}");
        prop_assert_eq!(
            HeldNameQuery::parse(Some(&written)),
            Ok(HeldNameQuery { after: Some(after), limit })
        );
    }

    /// The query of a list of files is bounded whatever is sent, and every path a site can have reads back.
    #[test]
    fn a_file_query_reads_back(
        text in any::<String>(),
        after in proptest::collection::vec("[a-zä€ .-]{1,60}", 1..=5),
        limit in 1..=MAX_PAGE,
    ) {
        if let Ok(query) = FileQuery::parse(Some(&text)) {
            prop_assert!((1..=MAX_PAGE).contains(&query.limit));
            prop_assert!(query.after.is_none_or(|after| after.len() <= MAX_PATH_BYTES));
        }
        let after = after.join("/");
        let mut escaped = String::new();
        for byte in after.bytes() {
            write!(escaped, "%{byte:02X}").unwrap();
        }
        prop_assert_eq!(
            FileQuery::parse(Some(&format!("after={escaped}&limit={limit}"))),
            Ok(FileQuery { after: Some(after), limit })
        );
    }

    /// The query of a text says what was written, in any order.
    #[test]
    fn the_query_of_a_text_reads_back(
        text in any::<String>(), dry_run in any::<bool>(), swapped in any::<bool>(), seconds in 0..86_400_i64,
        preset in prop::option::of(prop::sample::select(vec![("1h", Preset::Hour), ("permanent", Preset::Permanent)])),
        replace_files in any::<bool>(),
    ) {
        if let Ok(query) = TextQuery::parse(Some(&text)) {
            prop_assert!(query.lifetime.is_none() || text.contains('%') || text.contains("lifetime="));
        }
        let (written, lifetime) = match preset {
            Some((name, preset)) => (name.to_owned(), Lifetime::Preset(preset)),
            None => (
                format!("1970-01-01T{:02}:{:02}:{:02}Z", seconds / 3600, seconds / 60 % 60, seconds % 60),
                Lifetime::Until(seconds.saturating_mul(1000)),
            ),
        };
        let mut parts = [
            format!("dry_run={dry_run}"),
            format!("replace_files={replace_files}"),
            format!("lifetime={written}"),
        ];
        if swapped {
            parts.reverse();
        }
        prop_assert_eq!(
            TextQuery::parse(Some(&parts.join("&"))),
            Ok(TextQuery { dry_run, lifetime: Some(lifetime), replace_files })
        );
    }

    /// The stored form: it is valid, it reads back, and the order of the lists does not matter.
    #[test]
    fn a_document_and_its_reversed_lists_are_the_same(zone in zone()) {
        prop_assert_eq!(zone.validate(), vec![]);
        let stored = canonical(&zone.clone().canonical());
        let read: Zone = parse_writable(stored.as_bytes()).unwrap();
        prop_assert_eq!(&canonical(&read.clone().canonical()), &stored);
        prop_assert_eq!(read.policy(), zone.policy());
        let mut reversed = zone;
        reversed.hosting_roles.reverse();
        reversed.reserved_names.reverse();
        if let Some(accounts) = &mut reversed.hosting_accounts {
            accounts.reverse();
        }
        prop_assert_eq!(canonical(&reversed.canonical()), stored);
    }

    #[test]
    fn a_hold_never_ends_before_it_began(deleted_at in any::<i64>()) {
        prop_assert!(held_until(deleted_at) >= deleted_at);
    }

    /// A name is free at once exactly when its site was never published, or for less than a day.
    #[test]
    fn a_name_is_held_unless_it_was_hardly_used(
        first in any::<i64>(),
        near in -200_000_000_i64..200_000_000,
        far in any::<i64>(),
    ) {
        prop_assert_eq!(name_hold(None, far), None);
        for deleted_at in [first.saturating_add(near), far] {
            let used = i128::from(deleted_at).saturating_sub(i128::from(first));
            let expected = (!(0..86_400_000).contains(&used)).then(|| held_until(deleted_at));
            prop_assert_eq!(name_hold(Some(first), deleted_at), expected);
        }
    }
}
