//! The networks that an admin names as local (#54, ADR 0085): the field `networks` of the settings group `anonymous-sites`.
//!
//! Who may host without an account is decided by where they are ([`crate::client_ip::on_local_network`]). A private address says that by itself.
//! A global IPv6 address does not, and neither does one of `100.64.0.0/10`, which providers share among their customers and overlay networks use too.
//! So the operator says which of them are theirs.
//!
//! - **Strict**: an address with a prefix length and nothing in the host part, so a slip of the finger is an error and not another network.
//! - **Never the internet**: a block on public addresses has to be as small as what one site gets, [`WIDEST_V4`] and [`WIDEST_V6`]. Only one that is
//!   whole in a range which the internet does not route can be wider.
//! - It only says who is local. A proxy that nobody named stays a doubt, and so do the headers that name somebody else.

use std::fmt;
use std::net::IpAddr;

use crate::client_ip::{Block, LocalAddresses};
use crate::field::{FieldError, FieldErrorCode, JsonPointer};
use crate::query::quoted;

/// The most networks in the list.
pub const MOST_NETWORKS: usize = 16;

/// The shortest prefix of a block of public IPv4 addresses: 65 536 of them, what a large campus has.
pub const WIDEST_V4: u8 = 16;

/// The shortest prefix of a block of public IPv6 addresses: what a provider gives one site at most. A shorter one is that of a provider, with all
/// its customers.
pub const WIDEST_V6: u8 = 48;

/// The ranges that the internet does not route, as [`crate::client_ip::is_internal`] has them.
const UNROUTED: [&str; 8] = [
    "10.0.0.0/8",
    "100.64.0.0/10",
    "127.0.0.0/8",
    "169.254.0.0/16",
    "172.16.0.0/12",
    "192.168.0.0/16",
    "fc00::/7",
    "fe80::/10",
];

/// Where IPv4 addresses are written as IPv6 ones (RFC 6052, RFC 8215): behind a translator the whole IPv4 internet comes from here.
const TRANSLATED: &str = "64:ff9b::/32";

/// Why a text is not a network that counts as local.
#[derive(Debug, Clone, PartialEq, Eq)]
enum NetworkError {
    /// Not an address, a slash and a length.
    Shape,
    /// The address is not the first one of the block; this is the network that it lies in.
    HostPart(String),
    /// Written in another way than this.
    Spelling(String),
    /// More addresses than one site has; the shortest prefix.
    TooWide(u8),
    /// It stands for addresses of the IPv4 internet.
    Translated,
}

impl fmt::Display for NetworkError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Shape => f.write_str(
                "it is not an address block, such as 2001:db8:12::/48 or 198.51.100.0/24",
            ),
            Self::HostPart(network) => {
                write!(f, "the address is inside of a network; write {network}")
            }
            Self::Spelling(network) => write!(f, "write it as {network}"),
            Self::TooWide(shortest) => write!(
                f,
                "it has far more addresses than one site, so strangers would count as local; the shortest prefix here is /{shortest}"
            ),
            Self::Translated => {
                f.write_str("behind a translator the whole IPv4 internet comes from this range")
            }
        }
    }
}

/// Whether all of `block` lies in the block `range`.
fn is_in(block: &Block, range: &str) -> bool {
    Block::parse(range)
        .is_ok_and(|range| block.prefix() >= range.prefix() && range.contains(block.address()))
}

/// Reads a network that may count as local.
fn parse(text: &str) -> Result<Block, NetworkError> {
    // Without a length it would be one address, which nobody writes by accident here: `/32` or `/128` says it.
    let block = text
        .contains('/')
        .then(|| Block::parse(text).ok())
        .flatten()
        .ok_or(NetworkError::Shape)?;
    let network = format!("{}/{}", block.first(), block.prefix());
    if is_in(&block, TRANSLATED) {
        return Err(NetworkError::Translated);
    }
    let shortest = match block.address() {
        IpAddr::V4(_) => WIDEST_V4,
        IpAddr::V6(_) => WIDEST_V6,
    };
    if block.prefix() < shortest && !UNROUTED.iter().any(|range| is_in(&block, range)) {
        return Err(NetworkError::TooWide(shortest));
    }
    if block.first() != block.address() {
        return Err(NetworkError::HostPart(network));
    }
    if network != text {
        return Err(NetworkError::Spelling(network));
    }
    Ok(block)
}

/// Every error of the list at `field`.
pub(crate) fn check(field: &JsonPointer, networks: &[String]) -> Vec<FieldError> {
    let mut errors = Vec::new();
    if networks.len() > MOST_NETWORKS {
        errors.push(FieldError::new(
            field.clone(),
            FieldErrorCode::TooMany,
            format!(
                "{} networks given, at most {MOST_NETWORKS} are allowed",
                networks.len()
            ),
        ));
    }
    for (index, text) in networks.iter().enumerate() {
        if let Err(error) = parse(text) {
            errors.push(FieldError::new(
                field.index(index),
                FieldErrorCode::InvalidValue,
                format!("{}: {error}", quoted(text)),
            ));
        } else if let Some(first) = networks.iter().take(index).position(|other| other == text) {
            errors.push(FieldError::new(
                field.index(index),
                FieldErrorCode::Duplicate,
                format!("{} is already listed at {field}/{first}", quoted(text)),
            ));
        }
    }
    errors
}

/// The addresses that are local with these networks. One that breaks a rule, in a row that somebody changed by hand, counts for nothing.
#[must_use]
pub fn local_addresses(networks: &[String]) -> LocalAddresses {
    LocalAddresses::new(
        networks
            .iter()
            .filter_map(|text| parse(text).ok())
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::client_ip::is_internal;

    fn said(networks: &[&str]) -> Vec<(String, FieldErrorCode, String)> {
        let networks: Vec<String> = networks.iter().map(|text| (*text).to_owned()).collect();
        check(&JsonPointer::root().key("networks"), &networks)
            .into_iter()
            .map(|error| (error.pointer.to_string(), error.code, error.detail))
            .collect()
    }

    fn detail(network: &str) -> String {
        let mut errors = said(&[network]);
        let (pointer, code, detail) = errors.pop().unwrap_or_else(|| panic!("{network}"));
        assert_eq!(errors.len(), 0);
        assert_eq!(
            (pointer.as_str(), code),
            ("/networks/0", FieldErrorCode::InvalidValue)
        );
        detail
    }

    #[test]
    fn a_network_of_one_site_is_fine() {
        for network in [
            "198.51.0.0/16",
            "198.51.100.0/24",
            "198.51.100.7/32",
            "2001:db8:12::/48",
            "2001:db8:12:3400::/56",
            "2001:db8::1/128",
            // Wide, and not on the internet.
            "100.64.0.0/10",
            "10.0.0.0/8",
            "172.16.0.0/12",
            "fc00::/7",
            "fd00::/8",
            "fe80::/10",
        ] {
            assert_eq!(said(&[network]), Vec::new(), "{network}");
        }
    }

    #[test]
    fn the_internet_is_not_local() {
        let wide = "it has far more addresses than one site, so strangers would count as local; the shortest prefix here is";
        for (network, shortest) in [
            ("0.0.0.0/0", 16),
            // Nobody is told to write the internet instead.
            ("198.51.100.1/0", 16),
            ("::/0", 48),
            ("198.50.0.0/15", 16),
            ("2001:db8::/47", 48),
            // They have a range that is not routed, and more.
            ("100.0.0.0/9", 16),
            ("100.64.0.0/9", 16),
            ("8.0.0.0/7", 16),
            ("172.0.0.0/11", 16),
            ("f800::/5", 48),
        ] {
            assert_eq!(
                detail(network),
                format!("\"{network}\": {wide} /{shortest}")
            );
        }
        for network in ["64:ff9b::/96", "64:ff9b::c000:200/120", "64:ff9b:1::/48"] {
            assert_eq!(
                detail(network),
                format!(
                    "\"{network}\": behind a translator the whole IPv4 internet comes from this range"
                )
            );
        }
        assert_eq!(said(&["64:ff9c::/48"]), Vec::new());
    }

    /// The ranges are those that count as internal: their first and last addresses do, and the ones next to them do not.
    #[test]
    fn the_ranges_are_the_internal_ones() {
        for (first, last, next) in [
            ("10.0.0.0", "10.255.255.255", "11.0.0.0"),
            ("100.64.0.0", "100.127.255.255", "100.128.0.0"),
            ("127.0.0.0", "127.255.255.255", "128.0.0.0"),
            ("169.254.0.0", "169.254.255.255", "169.255.0.0"),
            ("172.16.0.0", "172.31.255.255", "172.32.0.0"),
            ("192.168.0.0", "192.168.255.255", "192.169.0.0"),
            ("fc00::", "fdff::", "fe00::"),
            ("fe80::", "febf::", "fec0::"),
        ] {
            for (address, internal) in [(first, true), (last, true), (next, false)] {
                let address = address.parse().unwrap();
                let in_a_range = UNROUTED
                    .iter()
                    .any(|range| Block::parse(range).unwrap().contains(address));
                assert_eq!(in_a_range, internal, "{address}");
                assert_eq!(is_internal(address), internal, "{address}");
            }
        }
    }

    #[test]
    fn a_slip_is_an_error() {
        for text in [
            "",
            "/",
            "/24",
            "198.51.100.0",
            "2001:db8::1",
            "198.51.100.0/",
            "198.51.100.0/33",
            "198.51.100.0/+24",
            "198.51.100/24",
            " 198.51.100.0/24",
            "198.51.100.0/24 ",
            "198.51.100.0/255.255.255.0",
            "2001:db8::/129",
            "2001:db8::/48/48",
            "example.com/24",
            "fe80::1%eth0/64",
        ] {
            assert!(detail(text).ends_with(
                ": it is not an address block, such as 2001:db8:12::/48 or 198.51.100.0/24"
            ));
        }
        for (text, network) in [
            ("198.51.100.7/24", "198.51.100.0/24"),
            ("198.51.101.0/22", "198.51.100.0/22"),
            ("2001:db8:12:3456::/56", "2001:db8:12:3400::/56"),
            ("10.1.0.0/8", "10.0.0.0/8"),
        ] {
            assert_eq!(
                detail(text),
                format!("\"{text}\": the address is inside of a network; write {network}")
            );
        }
        for (text, network) in [
            ("2001:DB8:12::/48", "2001:db8:12::/48"),
            ("2001:0db8:0012::/48", "2001:db8:12::/48"),
            ("198.51.100.0/024", "198.51.100.0/24"),
            ("::ffff:198.51.100.0/24", "198.51.100.0/24"),
        ] {
            assert_eq!(detail(text), format!("\"{text}\": write it as {network}"));
        }
    }

    #[test]
    fn the_list_is_short_and_has_nothing_twice() {
        let many: Vec<String> = (0..17).map(|n| format!("198.51.{n}.0/24")).collect();
        let field = JsonPointer::root().key("networks");
        assert_eq!(check(&field, &many[..16]), Vec::new());
        let errors = check(&field, &many);
        assert_eq!(errors.len(), 1);
        assert_eq!(
            (errors[0].code, errors[0].pointer.to_string().as_str()),
            (FieldErrorCode::TooMany, "/networks")
        );
        assert_eq!(
            errors[0].detail,
            "17 networks given, at most 16 are allowed"
        );
        assert_eq!(
            said(&["198.51.100.0/24", "fd00::/8", "198.51.100.0/24"]),
            [(
                "/networks/2".to_owned(),
                FieldErrorCode::Duplicate,
                "\"198.51.100.0/24\" is already listed at /networks/0".to_owned()
            )]
        );
        // One that is no network is said once.
        assert_eq!(said(&["x", "x"]).len(), 2);
    }

    #[test]
    fn only_what_keeps_the_rules_counts() {
        let network = |text: &str| Block::parse(text).unwrap();
        let networks = ["198.51.100.0/24", "::/0", "x", "2001:db8:12::/48"].map(str::to_owned);
        assert_eq!(
            local_addresses(&networks),
            LocalAddresses::new(vec![
                network("198.51.100.0/24"),
                network("2001:db8:12::/48")
            ])
        );
        assert_eq!(local_addresses(&[]), LocalAddresses::default());
    }
}
