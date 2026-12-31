//! The address of the client behind trusted reverse proxies (A-03 login throttling).
//!
//! The app sees the address of the TCP peer. Behind a reverse proxy (Caddy) that is the proxy,
//! so the login throttle per client address would become one global throttle. The operator
//! names the proxies (`STUFFCLOUD_TRUSTED_PROXIES`, addresses or CIDR blocks); then, and only
//! then, the `X-Forwarded-For` header is read:
//!
//! - the peer is not a trusted proxy: the peer is the client, every header is ignored (a
//!   client cannot choose its own address by sending the header);
//! - otherwise the entries of all `X-Forwarded-For` fields are read from the right (the hop
//!   closest to the app) to the left; the first entry that is not a trusted proxy is the
//!   client. An entry that is not an IP address stops the walk: the last trusted hop before it
//!   counts as the client (a proxy that wrote garbage is not believed further left).
//!
//! When a proxy is missing from the list, its address stands for every client behind it. The app
//! warns about that and grants no per-address exemption from the account rule. [`unlisted_proxy`]
//! recognises it (#146, #307, #327):
//!
//! - no list: the peer is on a local network;
//! - the peer is not on the list and forwards, whatever its address;
//! - the peer is on the list, but no client came out of the header (it is missing, broken or names
//!   only listed proxies), so the address that counts as the client is a proxy;
//! - the peer is on the list and the header names further hops beyond the client: the "client"
//!   forwarded for them, so it is a proxy itself.
//!
//! The address is only used as a throttle key in memory ([`Bucket`]: an IPv6 client is keyed
//! by its /64, which one subscriber usually holds entirely); it is never stored or logged.

use std::fmt;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};

/// What a proxy writes on a request that it passes on. No browser and no program sends one of them by itself, so whoever does is a proxy, or
/// says so. The names are in lower case.
pub const FORWARDING_HEADERS: [&str; 12] = [
    "x-forwarded-for",
    "forwarded",
    "x-real-ip",
    "true-client-ip",
    "x-client-ip",
    "x-original-forwarded-for",
    "x-forwarded-host",
    "x-forwarded-port",
    "x-forwarded-proto",
    "x-forwarded-server",
    "via",
    "cf-connecting-ip",
];

/// The headers besides `X-Forwarded-For` and `Forwarded` in which a proxy names the client ([`names_local_only`]). In lower case.
pub const CLIENT_HEADERS: [&str; 4] = [
    "x-real-ip",
    "true-client-ip",
    "x-client-ip",
    "x-original-forwarded-for",
];

/// What our Caddy writes on a request for the app when another proxy that it does not know, or that does not say whom it speaks for, stands in
/// front of it (`crate::caddy`). Caddy drops the `X-Forwarded-For` of such a proxy and names the proxy itself, so nothing else tells the app.
/// One that a client sends is removed there. It only ever takes a right away. In lower case.
pub const UNKNOWN_PROXY_MARK: &str = "x-stuffcloud-unknown-proxy";

/// An address block: an address and a prefix length.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Block {
    address: IpAddr,
    prefix: u8,
}

/// The value of `STUFFCLOUD_TRUSTED_PROXIES` is not a list of addresses and blocks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProxyListError(pub String);

impl fmt::Display for ProxyListError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{:?} is not an IP address or a CIDR block (such as 192.0.2.10 or 198.51.100.0/24)",
            self.0
        )
    }
}

impl std::error::Error for ProxyListError {}

/// The number of leading bits two addresses of the same family share, as 128-bit values.
fn bits(address: IpAddr) -> (u128, u8) {
    match address {
        IpAddr::V4(v4) => (u128::from(u32::from(v4)), 32),
        IpAddr::V6(v6) => (u128::from(v6), 128),
    }
}

/// Maps an IPv4-mapped IPv6 address (`::ffff:a.b.c.d`) to IPv4, so a dual-stack listener
/// treats it like the IPv4 address it is.
#[must_use]
pub fn canonical(address: IpAddr) -> IpAddr {
    match address {
        IpAddr::V6(v6) => v6.to_ipv4_mapped().map_or(address, IpAddr::V4),
        IpAddr::V4(_) => address,
    }
}

impl Block {
    /// The address before the slash.
    pub(crate) const fn address(&self) -> IpAddr {
        self.address
    }

    /// How many bits of it name the network.
    pub(crate) const fn prefix(&self) -> u8 {
        self.prefix
    }

    /// The first address of the block, which is how a network is written.
    pub(crate) fn first(&self) -> IpAddr {
        let (value, width) = bits(self.address);
        let host_bits = u32::from(width.saturating_sub(self.prefix));
        let first = value
            .checked_shr(host_bits)
            .and_then(|network| network.checked_shl(host_bits))
            .unwrap_or(0);
        match self.address {
            // An IPv4 address has 32 bits, so it fits.
            IpAddr::V4(_) => IpAddr::V4(Ipv4Addr::from(u32::try_from(first).unwrap_or(0))),
            IpAddr::V6(_) => IpAddr::V6(Ipv6Addr::from(first)),
        }
    }

    /// Parses `address` or `address/prefix`.
    ///
    /// # Errors
    ///
    /// When the text is neither, or the prefix is longer than the address.
    pub fn parse(text: &str) -> Result<Self, ProxyListError> {
        let invalid = || ProxyListError(text.to_owned());
        let (address, prefix) = match text.split_once('/') {
            Some((address, prefix)) => (address, Some(prefix)),
            None => (text, None),
        };
        let address = canonical(address.parse::<IpAddr>().map_err(|_bad| invalid())?);
        let (_, width) = bits(address);
        let prefix = match prefix {
            None => width,
            Some(digits) if !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()) => {
                digits.parse::<u8>().map_err(|_bad| invalid())?
            }
            Some(_) => return Err(invalid()),
        };
        if prefix > width {
            return Err(invalid());
        }
        Ok(Self { address, prefix })
    }

    /// Whether the block contains `address`.
    #[must_use]
    pub fn contains(&self, address: IpAddr) -> bool {
        let (mine, width) = bits(self.address);
        let (theirs, their_width) = bits(canonical(address));
        if width != their_width {
            return false;
        }
        // Both values are right-aligned in the same width; a shift by the whole width (a /0
        // block) leaves nothing to compare, so every address of the family matches.
        let host_bits = u32::from(width.saturating_sub(self.prefix));
        let network = |value: u128| value.checked_shr(host_bits).unwrap_or(0);
        network(mine) == network(theirs)
    }
}

/// The trusted reverse proxies.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProxyList(Vec<Block>);

impl ProxyList {
    /// Parses a comma-separated list of addresses and blocks; spaces around entries are
    /// ignored, an empty text is the empty list.
    ///
    /// # Errors
    ///
    /// The first entry that is not an address or a block.
    pub fn parse(text: &str) -> Result<Self, ProxyListError> {
        text.split(',')
            .map(str::trim)
            .filter(|entry| !entry.is_empty())
            .map(Block::parse)
            .collect::<Result<Vec<_>, _>>()
            .map(Self)
    }

    /// Whether `address` is a trusted proxy.
    #[must_use]
    pub fn contains(&self, address: IpAddr) -> bool {
        self.0.iter().any(|block| block.contains(address))
    }

    /// Whether the list is empty.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

/// What the forwarding hops of a request say about its client.
struct Hops {
    /// The client address, see the module documentation.
    client: IpAddr,
    /// Whether the header names anything beyond (left of) the client.
    beyond: bool,
}

/// Walks from `peer` through the `X-Forwarded-For` entries, right to left, to the client.
fn walk(peer: IpAddr, forwarded_for: &[&[u8]], trusted: &ProxyList) -> Hops {
    let mut client = canonical(peer);
    if !trusted.contains(client) {
        return Hops {
            client,
            beyond: false,
        };
    }
    let entries: Vec<&[u8]> = forwarded_for
        .iter()
        .flat_map(|field| field.split(|byte| *byte == b','))
        .map(<[u8]>::trim_ascii)
        .collect();
    let mut rest = entries.iter().rev();
    while let Some(entry) = rest.next() {
        let Some(address) = std::str::from_utf8(entry)
            .ok()
            .and_then(|text| text.parse::<IpAddr>().ok())
            .map(canonical)
        else {
            break;
        };
        client = address;
        if !trusted.contains(address) {
            return Hops {
                client,
                beyond: rest.any(|entry| !entry.is_empty()),
            };
        }
    }
    Hops {
        client,
        beyond: false,
    }
}

/// The client address of a request from `peer` with these `X-Forwarded-For` field values; see
/// the module documentation.
#[must_use]
pub fn client_address(peer: IpAddr, forwarded_for: &[&[u8]], trusted: &ProxyList) -> IpAddr {
    walk(peer, forwarded_for, trusted).client
}

/// The client that the web server names to `edge`: the one address in the one `X-Forwarded-For` field, which it writes itself
/// (ADR 0049). `None` for anything else.
#[must_use]
pub fn named_client(forwarded_for: &[&[u8]]) -> Option<IpAddr> {
    let [one] = forwarded_for else {
        return None;
    };
    std::str::from_utf8(one).ok()?.parse().ok().map(canonical)
}

/// The line that an address stands for: an IPv4 address itself, and of an IPv6 address the first 56 bits. That is what one
/// home usually gets, with 256 networks of the size of a [`Bucket`] in it.
#[must_use]
pub fn line_of(address: IpAddr) -> IpAddr {
    match canonical(address) {
        IpAddr::V4(v4) => IpAddr::V4(v4),
        IpAddr::V6(v6) => {
            let [a, b, c, d, ..] = v6.segments();
            IpAddr::V6(Ipv6Addr::new(a, b, c, d & 0xff00, 0, 0, 0, 0))
        }
    }
}

/// The network that an address belongs to: the first 24 bits of an IPv4 address, and the first 48 of an IPv6 address. One customer of
/// a hoster or of a tunnel broker easily gets that much, with 256 lines ([`line_of`]) in it.
#[must_use]
pub fn network_of(address: IpAddr) -> IpAddr {
    match canonical(address) {
        IpAddr::V4(v4) => {
            let [a, b, c, _] = v4.octets();
            IpAddr::V4(Ipv4Addr::new(a, b, c, 0))
        }
        IpAddr::V6(v6) => {
            let [a, b, c, ..] = v6.segments();
            IpAddr::V6(Ipv6Addr::new(a, b, c, 0, 0, 0, 0, 0))
        }
    }
}

/// Whether an address is in the shared space of RFC 6598 (`100.64.0.0/10`), which providers put their customers in. Overlay networks use it too.
fn is_shared(address: IpAddr) -> bool {
    matches!(canonical(address), IpAddr::V4(v4) if {
        let [first, second, ..] = v4.octets();
        first == 100 && (second & 0b1100_0000) == 0b0100_0000
    })
}

/// Whether an address belongs to a local network rather than to the internet: loopback,
/// private (RFC 1918), shared (RFC 6598, `100.64.0.0/10`), link-local, and for IPv6 unique local
/// (`fc00::/7`) and link-local (`fe80::/10`) addresses. An IPv4-mapped address counts as its
/// IPv4 address. The unspecified address is none of them.
#[must_use]
pub fn is_internal(address: IpAddr) -> bool {
    match canonical(address) {
        IpAddr::V4(v4) => {
            v4.is_loopback() || v4.is_private() || v4.is_link_local() || is_shared(address)
        }
        IpAddr::V6(v6) => v6.is_loopback() || v6.is_unique_local() || v6.is_unicast_link_local(),
    }
}

/// Which addresses are in a local network for sure: those that are [`is_internal`] and not shared among the customers of a provider, and those
/// of the networks that an admin named ([`crate::local_networks`]). It is for hosting without an account and for nothing else.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LocalAddresses(Vec<Block>);

impl LocalAddresses {
    /// With these networks of the operator.
    #[must_use]
    pub const fn new(networks: Vec<Block>) -> Self {
        Self(networks)
    }

    fn has(&self, address: IpAddr) -> bool {
        (is_internal(address) && !is_shared(address))
            || self.0.iter().any(|network| network.contains(address))
    }
}

/// An address as proxies write it: alone, in brackets, or with a port.
fn written_address(text: &str) -> Option<IpAddr> {
    let bare = text
        .strip_prefix('[')
        .and_then(|rest| rest.strip_suffix(']'))
        .unwrap_or(text);
    bare.parse()
        .or_else(|_with_a_port| text.parse::<SocketAddr>().map(|socket| socket.ip()))
        .ok()
}

/// Whether the value of one of the [`CLIENT_HEADERS`] names addresses of the local network and nothing else. What cannot be read could be anybody,
/// and so could nothing. `local` says which addresses these are.
///
/// A listed proxy can set such a header and pass on the `X-Forwarded-For` that the client wrote. Then this one says who it is (ADR 0083).
#[must_use]
pub fn names_local_only(value: &[u8], local: &LocalAddresses) -> bool {
    std::str::from_utf8(value).is_ok_and(|text| {
        text.split(',')
            .all(|entry| written_address(entry.trim()).is_some_and(|address| local.has(address)))
    })
}

/// The same for a value of `Forwarded` (RFC 7239): every `for` in it has to be an address of the local network. Without one it names nobody.
///
/// It is cut at every comma and semicolon, also at one in quotation marks: what a client leaves open there hides nothing that a proxy adds behind it.
#[must_use]
pub fn forwarded_names_local_only(value: &[u8], local: &LocalAddresses) -> bool {
    std::str::from_utf8(value).is_ok_and(|text| {
        text.split([',', ';'])
            .filter_map(|pair| pair.split_once('='))
            .filter(|(name, _)| name.trim().eq_ignore_ascii_case("for"))
            .all(|(_, node)| {
                let address = written_address(node.trim().trim_matches('"'));
                address.is_some_and(|address| local.has(address))
            })
    })
}

/// Whether the client address of a request ([`client_address`]) probably stands for every client
/// behind a reverse proxy that is missing from the list; the rules are in the module documentation.
/// `forwarding` says whether the request carries forwarding headers at all (`X-Forwarded-For` or
/// `Forwarded`).
///
/// A peer off a non-empty list without forwarding headers is a client that reached the app directly,
/// taken at its word. A client behind a listed proxy that appends to the header it received can name
/// hops of its own; it then only loses its own exemption.
#[must_use]
pub fn unlisted_proxy(
    peer: IpAddr,
    forwarded_for: &[&[u8]],
    trusted: &ProxyList,
    forwarding: bool,
) -> bool {
    if trusted.is_empty() {
        return is_internal(peer);
    }
    if !trusted.contains(peer) {
        return forwarding;
    }
    let hops = walk(peer, forwarded_for, trusted);
    hops.beyond || trusted.contains(hops.client)
}

/// Whether a request surely comes from a local network, without a proxy in between that the operator did not name. The arguments are
/// those of [`unlisted_proxy`]; `forwarding` may count more headers than those two ([`FORWARDING_HEADERS`]).
///
/// It is for what is open to everybody in the local network and to nobody else (ADR 0083), so every doubt means no: a client with an
/// address of the internet, a proxy that is not on the list, a header that names further hops, and no list although something was
/// forwarded. So does an address that providers share among their customers (`100.64.0.0/10`), although [`is_internal`] counts it, unless `local` has it.
/// `local` widens only which addresses are local. It takes no doubt away.
/// A peer in the local network that forwards nothing is a client there, also without a list.
#[must_use]
pub fn on_local_network(
    peer: IpAddr,
    forwarded_for: &[&[u8]],
    trusted: &ProxyList,
    forwarding: bool,
    local: &LocalAddresses,
) -> bool {
    let doubtful = if trusted.is_empty() {
        forwarding
    } else {
        unlisted_proxy(peer, forwarded_for, trusted, forwarding)
    };
    !doubtful && local.has(client_address(peer, forwarded_for, trusted))
}

/// The throttle key of a client address: IPv4 as it is, IPv6 by its /64.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Bucket {
    /// An IPv4 address.
    V4([u8; 4]),
    /// The first 64 bits of an IPv6 address.
    V6([u8; 8]),
}

impl Bucket {
    /// The bucket of an address.
    #[must_use]
    pub fn of(address: IpAddr) -> Self {
        match canonical(address) {
            IpAddr::V4(v4) => Self::V4(v4.octets()),
            IpAddr::V6(v6) => {
                let [a, b, c, d, ..] = v6.segments();
                let mut prefix = [0_u8; 8];
                for (slot, segment) in prefix.as_chunks_mut::<2>().0.iter_mut().zip([a, b, c, d]) {
                    *slot = segment.to_be_bytes();
                }
                Self::V6(prefix)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::net::{Ipv4Addr, Ipv6Addr};

    use super::*;

    fn ip(text: &str) -> IpAddr {
        text.parse().unwrap()
    }

    fn list(text: &str) -> ProxyList {
        ProxyList::parse(text).unwrap()
    }

    #[test]
    fn a_local_client_is_one_without_a_doubt() {
        let nobody = ProxyList::default();
        let local = |peer: &str, fields: &[&[u8]], trusted: &ProxyList, forwarding| {
            on_local_network(
                ip(peer),
                fields,
                trusted,
                forwarding,
                &LocalAddresses::default(),
            )
        };
        for peer in [
            "192.168.1.9",
            "10.0.0.1",
            "127.0.0.1",
            "::1",
            "fd00::9",
            "fe80::1",
        ] {
            assert!(local(peer, &[], &nobody, false), "{peer}");
            // Something forwarded, and nobody said who may.
            assert!(!local(peer, &[b"192.168.1.9"], &nobody, true), "{peer}");
            assert!(!local(peer, &[], &nobody, true), "{peer}");
        }
        for peer in [
            "203.0.113.5",
            "2001:db8::1",
            "0.0.0.0",
            "::",
            // Providers share these among their customers.
            "100.64.0.0",
            "100.127.255.255",
            "::ffff:100.64.0.1",
        ] {
            assert!(!local(peer, &[], &nobody, false), "{peer}");
        }

        let listed = list("172.18.0.2");
        let through = |fields: &[&[u8]]| local("172.18.0.2", fields, &listed, true);
        assert!(through(&[b"192.168.1.9"]));
        assert!(through(&[b"fd00::9"]));
        assert!(!through(&[b"203.0.113.5"]));
        assert!(!through(&[b"2001:db8::1"]));
        assert!(!through(&[b"100.64.0.1"]));
        // The proxy names nobody, garbage, itself, or somebody who forwarded too.
        assert!(!through(&[]));
        assert!(!through(&[b"unknown"]));
        assert!(!through(&[b"172.18.0.2"]));
        assert!(!through(&[b"203.0.113.5, 192.168.1.9"]));
        assert!(!through(&[b"192.168.1.8", b"192.168.1.9"]));
        // Past the proxy: only without a header.
        assert!(local("192.168.1.9", &[], &listed, false));
        assert!(!local("192.168.1.9", &[b"192.168.1.9"], &listed, true));
        assert!(!local("203.0.113.5", &[b"192.168.1.9"], &listed, true));
        assert!(!local("203.0.113.5", &[], &listed, false));
    }

    #[test]
    fn another_header_names_local_clients_only() {
        let nothing_more = LocalAddresses::default();
        let names_local_only = |value: &[u8]| names_local_only(value, &nothing_more);
        let forwarded_names_local_only =
            |value: &[u8]| forwarded_names_local_only(value, &nothing_more);
        for local in [
            "192.168.1.9",
            " 10.0.0.1 , fd00::9",
            "192.168.1.9:4711",
            "[fd00::9]",
            "[fd00::9]:4711",
            "::ffff:192.168.1.9",
        ] {
            assert!(names_local_only(local.as_bytes()), "{local}");
            let forwarded = local
                .split(',')
                .map(|entry| format!("proto=https; For=\"{}\"", entry.trim()))
                .collect::<Vec<_>>()
                .join(", ");
            assert!(
                forwarded_names_local_only(forwarded.as_bytes()),
                "{forwarded}"
            );
        }
        for other in [
            "203.0.113.9",
            "2001:db8::9",
            "100.64.0.9",
            "192.168.1.9, 203.0.113.9",
            "203.0.113.9, 192.168.1.9",
            "[2001:db8::9]:4711",
            "203.0.113.9:4711",
            "",
            "192.168.1.9,",
            "unknown",
            "_hidden",
            "[192.168.1.9",
            "192.168.1.9]",
        ] {
            assert!(!names_local_only(other.as_bytes()), "{other}");
            let forwarded = format!("for={}", other.replace(',', ",for="));
            assert!(
                !forwarded_names_local_only(forwarded.as_bytes()),
                "{forwarded}"
            );
        }
        assert!(!names_local_only(b"\xff"));
        assert!(!forwarded_names_local_only(b"\xff"));
        // Nobody is named, or it is about something else.
        for nobody in [
            "",
            "proto=https;by=203.0.113.9",
            "for",
            "before=203.0.113.9",
        ] {
            assert!(forwarded_names_local_only(nobody.as_bytes()), "{nobody}");
        }
        // The client has left a quotation mark open.
        for hidden in [
            "for=\"192.168.1.9, for=203.0.113.9",
            "for=192.168.1.9;by=\"a, FOR = 203.0.113.9",
        ] {
            assert!(!forwarded_names_local_only(hidden.as_bytes()), "{hidden}");
        }
    }

    /// What an admin names is local, in every place where an address can be. It lifts no doubt.
    #[test]
    fn the_networks_of_the_operator_are_local_too() {
        let blocks = ["100.64.0.0/10", "2001:db8:12::/48", "198.51.100.0/24"];
        let networks = LocalAddresses::new(blocks.map(|text| Block::parse(text).unwrap()).to_vec());
        let nothing_more = LocalAddresses::default();
        let proxies = list("192.0.2.10");
        for (address, own) in [
            ("100.64.0.9", true),
            ("100.127.255.255", true),
            ("2001:db8:12:ffff::9", true),
            ("::ffff:198.51.100.9", true),
            ("100.128.0.0", false),
            ("2001:db8:13::9", false),
            ("198.51.101.9", false),
        ] {
            let client = ip(address);
            let nobody = ProxyList::default();
            for trusted in [&nobody, &proxies] {
                assert_eq!(
                    on_local_network(client, &[], trusted, false, &networks),
                    own,
                    "{address}"
                );
                assert!(!on_local_network(
                    client,
                    &[],
                    trusted,
                    false,
                    &nothing_more
                ));
                // It forwards, and nobody said that it may.
                assert!(!on_local_network(client, &[], trusted, true, &networks));
            }
            let header = address.as_bytes();
            let behind = |fields: &[&[u8]]| {
                on_local_network(ip("192.0.2.10"), fields, &proxies, true, &networks)
            };
            assert_eq!(behind(&[header]), own, "{address}");
            // A further hop that nobody named.
            assert!(!behind(&[b"192.168.1.9", header]));
            assert_eq!(names_local_only(header, &networks), own);
            assert!(!names_local_only(header, &nothing_more));
            let forwarded = format!("for=\"[{address}]\"");
            assert_eq!(
                forwarded_names_local_only(forwarded.as_bytes(), &networks),
                own
            );
        }
        // Those that are local anyway stay so.
        assert!(on_local_network(
            ip("192.168.1.9"),
            &[],
            &proxies,
            false,
            &networks
        ));
    }

    #[test]
    fn a_block_knows_its_first_address() {
        for (text, first, prefix) in [
            ("198.51.100.77/24", "198.51.100.0", 24),
            ("198.51.100.77", "198.51.100.77", 32),
            ("198.51.100.77/0", "0.0.0.0", 0),
            ("255.255.255.255/1", "128.0.0.0", 1),
            ("2001:db8:12:3456::7/56", "2001:db8:12:3400::", 56),
            ("2001:db8::7", "2001:db8::7", 128),
            ("2001:db8::7/0", "::", 0),
        ] {
            let block = Block::parse(text).unwrap();
            assert_eq!(
                (block.first(), block.prefix()),
                (ip(first), prefix),
                "{text}"
            );
            assert_eq!(block.address(), ip(text.split('/').next().unwrap()));
        }
    }

    #[test]
    fn blocks() {
        let block = Block::parse("198.51.100.0/24").unwrap();
        assert!(block.contains(ip("198.51.100.0")));
        assert!(block.contains(ip("198.51.100.255")));
        assert!(!block.contains(ip("198.51.101.0")));
        assert!(!block.contains(ip("198.51.99.255")));
        assert!(block.contains(ip("::ffff:198.51.100.7")));
        assert!(!block.contains(ip("2001:db8::1")));
        let single = Block::parse("192.0.2.10").unwrap();
        assert!(single.contains(ip("192.0.2.10")));
        assert!(!single.contains(ip("192.0.2.11")));
        let all = Block::parse("0.0.0.0/0").unwrap();
        assert!(all.contains(ip("203.0.113.9")));
        assert!(!all.contains(ip("2001:db8::1")));
        let v6 = Block::parse("2001:db8::/32").unwrap();
        assert!(v6.contains(ip("2001:db8:ffff::1")));
        assert!(!v6.contains(ip("2001:db9::1")));
        assert!(!v6.contains(ip("192.0.2.1")));
        let host = Block::parse("2001:db8::1/128").unwrap();
        assert!(host.contains(ip("2001:db8::1")));
        assert!(!host.contains(ip("2001:db8::2")));
        assert!(Block::parse("::/0").unwrap().contains(ip("2001:db8::5")));
        // An IPv4-mapped address is IPv4, prefix included.
        assert!(
            Block::parse("::ffff:192.0.2.0/24")
                .unwrap()
                .contains(ip("192.0.2.5"))
        );
        assert!(Block::parse("::ffff:192.0.2.0/120").is_err());
        assert!(
            Block::parse("::ffff:192.0.2.1")
                .unwrap()
                .contains(ip("192.0.2.1"))
        );
        let odd = Block::parse("192.0.2.128/25").unwrap();
        assert!(odd.contains(ip("192.0.2.200")));
        assert!(!odd.contains(ip("192.0.2.127")));
    }

    #[test]
    fn invalid_blocks() {
        for bad in [
            "",
            "x",
            "192.0.2.1/33",
            "2001:db8::/129",
            "192.0.2.1/",
            "192.0.2.1/+8",
            "192.0.2.1/ 8",
            "192.0.2.1/300",
            "192.0.2.1/8/8",
            "192.0.2.256",
        ] {
            assert_eq!(
                Block::parse(bad),
                Err(ProxyListError(bad.to_owned())),
                "{bad}"
            );
        }
        assert_eq!(
            ProxyListError("x".to_owned()).to_string(),
            "\"x\" is not an IP address or a CIDR block (such as 192.0.2.10 or 198.51.100.0/24)"
        );
    }

    #[test]
    fn lists() {
        assert!(ProxyList::parse("").unwrap().is_empty());
        assert!(ProxyList::parse(" , ").unwrap().is_empty());
        let two = list(" 192.0.2.10 , 2001:db8::/32");
        assert!(!two.is_empty());
        assert!(two.contains(ip("192.0.2.10")));
        assert!(two.contains(ip("2001:db8::7")));
        assert!(!two.contains(ip("192.0.2.11")));
        assert_eq!(
            ProxyList::parse("192.0.2.10,nope"),
            Err(ProxyListError("nope".to_owned()))
        );
    }

    #[test]
    fn an_untrusted_peer_is_the_client() {
        let proxies = list("192.0.2.10");
        let peer = ip("203.0.113.5");
        assert_eq!(client_address(peer, &[b"198.51.100.1"], &proxies), peer);
        assert_eq!(client_address(peer, &[], &ProxyList::default()), peer);
        assert_eq!(
            client_address(ip("::ffff:203.0.113.5"), &[b"198.51.100.1"], &proxies),
            peer
        );
    }

    #[test]
    fn behind_a_trusted_proxy_the_rightmost_untrusted_entry_is_the_client() {
        let proxies = list("192.0.2.10, 192.0.2.11");
        let proxy = ip("192.0.2.10");
        assert_eq!(
            client_address(proxy, &[b"198.51.100.1, 203.0.113.7"], &proxies),
            ip("203.0.113.7")
        );
        assert_eq!(
            client_address(
                proxy,
                &[b"198.51.100.1", b"203.0.113.7, 192.0.2.11"],
                &proxies
            ),
            ip("203.0.113.7")
        );
        assert_eq!(
            client_address(proxy, &[b" 2001:db8::9 "], &proxies),
            ip("2001:db8::9")
        );
        // No header: the proxy itself.
        assert_eq!(client_address(proxy, &[], &proxies), proxy);
        // Only trusted hops: the leftmost of them.
        assert_eq!(
            client_address(proxy, &[b"192.0.2.11"], &proxies),
            ip("192.0.2.11")
        );
        // Garbage stops the walk at the last trusted hop.
        assert_eq!(
            client_address(proxy, &[b"203.0.113.7, unknown"], &proxies),
            proxy
        );
        // Not UTF-8 counts as garbage too: at the right it stops at the peer, further left at
        // the trusted hop passed so far.
        assert_eq!(
            client_address(proxy, &[b"203.0.113.7, 192.0.2.11, \xff"], &proxies),
            proxy
        );
        assert_eq!(
            client_address(proxy, &[b"203.0.113.7, \xff, 192.0.2.11"], &proxies),
            ip("192.0.2.11")
        );
        assert_eq!(client_address(proxy, &[b""], &proxies), proxy);
        assert_eq!(
            client_address(proxy, &[b"::ffff:203.0.113.8"], &proxies),
            ip("203.0.113.8")
        );
    }

    #[test]
    fn internal_addresses_and_their_edges() {
        for internal in [
            "127.0.0.1",
            "127.255.255.255",
            "10.0.0.0",
            "10.255.255.255",
            "172.16.0.0",
            "172.31.255.255",
            "192.168.0.0",
            "192.168.255.255",
            "169.254.0.1",
            "100.64.0.0",
            "100.127.255.255",
            "::1",
            "::ffff:10.1.2.3",
            "fc00::1",
            "fdff:ffff::1",
            "fe80::1",
            "febf::1",
        ] {
            assert!(is_internal(ip(internal)), "{internal}");
        }
        for external in [
            "0.0.0.0",
            "9.255.255.255",
            "11.0.0.0",
            "172.15.255.255",
            "172.32.0.0",
            "192.167.255.255",
            "192.169.0.0",
            "169.253.255.255",
            "169.255.0.0",
            "100.63.255.255",
            "100.128.0.0",
            "99.64.0.0",
            "101.64.0.0",
            "192.0.2.1",
            "203.0.113.9",
            "::",
            "::2",
            "fbff::1",
            "fe00::1",
            "fec0::1",
            "2001:db8::1",
            "::ffff:192.0.2.1",
        ] {
            assert!(!is_internal(ip(external)), "{external}");
        }
    }

    #[test]
    fn without_a_list_an_unlisted_proxy_is_a_local_peer() {
        let none = ProxyList::default();
        for forwarding in [false, true] {
            assert!(unlisted_proxy(ip("172.18.0.3"), &[], &none, forwarding));
            assert!(unlisted_proxy(ip("::1"), &[], &none, forwarding));
            assert!(!unlisted_proxy(ip("203.0.113.5"), &[], &none, forwarding));
        }
    }

    /// #307, #327: a list that misses the proxy's current address is no better than none when the
    /// peer forwards for someone else, whatever network the peer is in.
    #[test]
    fn a_peer_that_forwards_but_is_not_listed_is_an_unlisted_proxy() {
        let listed = list("192.0.2.10, 172.18.0.0/16");
        for peer in [
            "172.19.0.3",
            "fd00::2",
            "::ffff:10.0.0.2",
            "203.0.113.5",
            "2001:db8::5",
        ] {
            let fields: [&[u8]; 1] = [b"198.51.100.1"];
            assert!(unlisted_proxy(ip(peer), &fields, &listed, true), "{peer}");
            // The `Forwarded` header alone.
            assert!(unlisted_proxy(ip(peer), &[], &listed, true), "{peer}");
            // Without forwarding headers it is a client, taken at its word.
            assert!(!unlisted_proxy(ip(peer), &[], &listed, false), "{peer}");
        }
    }

    /// #327: a listed proxy is one only as long as it names a client.
    #[test]
    fn a_listed_peer_that_names_no_client_counts_as_unlisted() {
        let listed = list("192.0.2.10, 172.18.0.0/16");
        let peer = ip("172.18.0.3");
        let named = |fields: &[&[u8]]| !unlisted_proxy(peer, fields, &listed, true);
        assert!(named(&[b"203.0.113.9"]));
        assert!(named(&[b"203.0.113.9, 192.0.2.10"]));
        assert!(named(&[b"203.0.113.9", b"172.18.0.4"]));
        // A client on the local network is a client.
        assert!(named(&[b"10.1.2.3"]));
        // No header, only listed hops, garbage in place of the client.
        assert!(!named(&[]));
        assert!(unlisted_proxy(peer, &[], &listed, false));
        assert!(!named(&[b""]));
        assert!(!named(&[b"192.0.2.10"]));
        assert!(!named(&[b"203.0.113.9, unknown"]));
        assert!(!named(&[b"203.0.113.9, \xff, 192.0.2.10"]));
    }

    /// #327: client, unlisted proxy, listed proxy, app: the hop that came out as the client
    /// forwarded for someone, so it is no client.
    #[test]
    fn a_hop_beyond_the_client_makes_it_an_unlisted_proxy() {
        let listed = list("192.0.2.10");
        let peer = ip("192.0.2.10");
        let unlisted = |fields: &[&[u8]]| unlisted_proxy(peer, fields, &listed, true);
        assert!(unlisted(&[b"203.0.113.9, 198.51.100.7"]));
        assert!(unlisted(&[b"203.0.113.9", b"198.51.100.7"]));
        assert!(unlisted(&[b"203.0.113.9, 198.51.100.7, 192.0.2.10"]));
        // Whatever the hop beyond is called.
        assert!(unlisted(&[b"unknown, 198.51.100.7"]));
        assert!(unlisted(&[b"\xff,, 198.51.100.7"]));
        // Empty list elements are no hops.
        assert!(!unlisted(&[b", \t, 198.51.100.7"]));
        assert!(!unlisted(&[b"", b"198.51.100.7"]));
    }

    #[test]
    fn buckets() {
        assert_eq!(
            Bucket::of(ip("192.0.2.1")),
            Bucket::V4(Ipv4Addr::new(192, 0, 2, 1).octets())
        );
        assert_eq!(
            Bucket::of(ip("::ffff:192.0.2.1")),
            Bucket::of(ip("192.0.2.1"))
        );
        assert_eq!(
            Bucket::of(ip("2001:db8:1:2:aaaa::1")),
            Bucket::of(ip("2001:db8:1:2:bbbb::2"))
        );
        assert_ne!(
            Bucket::of(ip("2001:db8:1:2::1")),
            Bucket::of(ip("2001:db8:1:3::1"))
        );
        assert_eq!(
            Bucket::of(IpAddr::V6(Ipv6Addr::new(
                0x2001, 0xdb8, 0x1234, 0x5678, 9, 9, 9, 9
            ))),
            Bucket::V6([0x20, 0x01, 0x0d, 0xb8, 0x12, 0x34, 0x56, 0x78])
        );
    }

    #[test]
    fn a_line_is_an_ipv4_address_or_56_bits_of_ipv6() {
        for (address, line) in [
            ("192.0.2.1", "192.0.2.1"),
            ("::ffff:192.0.2.1", "192.0.2.1"),
            ("2001:db8:1:2ff:3:4:5:6", "2001:db8:1:200::"),
            ("2001:db8:1:200::", "2001:db8:1:200::"),
            ("2001:db8:1:300::1", "2001:db8:1:300::"),
        ] {
            assert_eq!(line_of(ip(address)), ip(line), "{address}");
        }
    }

    #[test]
    fn a_network_is_24_bits_of_ipv4_or_48_of_ipv6() {
        for (address, network) in [
            ("192.0.2.255", "192.0.2.0"),
            ("::ffff:192.0.2.1", "192.0.2.0"),
            ("198.51.100.0", "198.51.100.0"),
            ("2001:db8:1:ffff:3:4:5:6", "2001:db8:1::"),
            ("2001:db8:2::1", "2001:db8:2::"),
        ] {
            assert_eq!(network_of(ip(address)), ip(network), "{address}");
        }
    }

    #[test]
    fn the_web_server_names_one_client() {
        let named = |fields: &[&str]| {
            let fields: Vec<&[u8]> = fields.iter().map(|field| field.as_bytes()).collect();
            named_client(&fields).map(|address| address.to_string())
        };
        assert_eq!(named(&["192.0.2.1"]).unwrap(), "192.0.2.1");
        assert_eq!(named(&["2001:db8::1"]).unwrap(), "2001:db8::1");
        assert_eq!(named(&["::ffff:192.0.2.1"]).unwrap(), "192.0.2.1");
        for fields in [
            &[][..],
            &["192.0.2.1", "192.0.2.1"],
            &["192.0.2.1, 192.0.2.2"],
            &["192.0.2.1 "],
            &["192.0.2.1:80"],
            &["unknown"],
            &[""],
        ] {
            assert_eq!(named(fields), None, "{fields:?}");
        }
        assert_eq!(named_client(&[b"\xff"]), None);
    }
}
