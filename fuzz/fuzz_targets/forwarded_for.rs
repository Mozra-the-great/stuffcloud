//! Feeds a trusted-proxy list (first line) and `X-Forwarded-For` values (one field per further
//! line) to `stuffcloud_core::client_ip`. Fails on a panic and when the client address breaks a
//! rule: an untrusted peer is always the client whatever the header says; behind a trusted peer
//! the client is the peer or one of the header's entries; every listed block contains its own
//! address; an address is internal exactly when its canonical form is; and a request is taken for
//! one through an unlisted proxy exactly by the rules restated here: without a list a local peer,
//! with one a peer off it that forwards (#307), or a listed peer whose header names no client or
//! names hops beyond it (#327). A header that names a client from the internet is never local, whatever a client writes in front
//! of it (#54). `edge` takes one field with one address for the client, and nothing else.
#![no_main]

use std::net::IpAddr;

use libfuzzer_sys::fuzz_target;
use stuffcloud_core::client_ip::{
    Block, Bucket, LocalAddresses, ProxyList, canonical, client_address,
    forwarded_names_local_only, is_internal, named_client, names_local_only, unlisted_proxy,
};
use stuffcloud_core::local_networks::local_addresses;

fuzz_target!(|data: &[u8]| {
    let mut lines = data.split(|byte| *byte == b'\n');
    let Some(first) = lines.next() else {
        return;
    };
    let fields: Vec<&[u8]> = lines.collect();
    // What `edge` reads (ADR 0060): one field that is one address, whatever stands in the list.
    let whole = |field: &[u8]| std::str::from_utf8(field).ok()?.parse::<IpAddr>().ok();
    let named = named_client(&fields);
    assert_eq!(
        named,
        whole(fields.first().copied().unwrap_or_default())
            .map(canonical)
            .filter(|_address| fields.len() == 1)
    );
    // The first line as a network of the operator (ADR 0085): it is never most of the internet, and widens nothing but itself.
    let network = std::str::from_utf8(first).ok().unwrap_or_default();
    let networks = local_addresses(&[network.to_owned()]);
    let named = (networks != LocalAddresses::default()).then(|| {
        let block = Block::parse(network).expect("a network is a block");
        let (address, length) = network.split_once('/').expect("a network has a length");
        let address: IpAddr = address.parse().expect("a network has an address");
        let length: u8 = length.parse().expect("the length is a number");
        let narrow = length >= if address.is_ipv4() { 16 } else { 48 };
        assert!(narrow || is_internal(address));
        block
    });
    for field in &fields {
        if names_local_only(field, &networks)
            && let Some(address) = whole(field)
        {
            assert!(is_internal(address) || named.is_some_and(|block| block.contains(address)));
        }
    }
    let networks = LocalAddresses::default();
    for field in &fields {
        // A proxy adds the address behind what the client wrote.
        for (local, outside) in [
            (
                names_local_only as fn(&[u8], &LocalAddresses) -> bool,
                &b",203.0.113.9"[..],
            ),
            (forwarded_names_local_only, b",for=203.0.113.9"),
        ] {
            assert!(!local(&[field, outside].concat(), &networks));
        }
        if names_local_only(field, &networks)
            && let Some(address) = whole(field)
        {
            assert!(is_internal(address));
        }
    }
    let Ok(list_text) = std::str::from_utf8(first) else {
        return;
    };
    let Ok(proxies) = ProxyList::parse(list_text) else {
        return;
    };
    for entry in list_text
        .split(',')
        .map(str::trim)
        .filter(|e| !e.is_empty())
    {
        let block = Block::parse(entry).expect("an entry of a parsed list parses");
        let address: IpAddr = entry.split('/').next().unwrap().parse().unwrap();
        assert!(block.contains(address));
    }
    let entries: Vec<IpAddr> = fields
        .iter()
        .flat_map(|field| field.split(|byte| *byte == b','))
        .filter_map(|entry| std::str::from_utf8(entry).ok())
        .filter_map(|entry| entry.trim_ascii().parse::<IpAddr>().ok())
        .map(canonical)
        .collect();
    // The hops as text, empty list elements included; a client is named when the first hop from
    // the right that is no listed proxy is an address with nothing but empty elements before it.
    let hops: Vec<&[u8]> = fields
        .iter()
        .flat_map(|field| field.split(|byte| *byte == b','))
        .map(<[u8]>::trim_ascii)
        .collect();
    let address = |hop: &[u8]| std::str::from_utf8(hop).ok()?.parse::<IpAddr>().ok();
    let names_a_client = hops
        .iter()
        .rposition(|hop| address(hop).is_none_or(|found| !proxies.contains(found)))
        .is_some_and(|at| {
            address(hops[at]).is_some() && hops[..at].iter().all(|hop| hop.is_empty())
        });
    let peers: [IpAddr; 3] = [
        "203.0.113.5".parse().unwrap(),
        "2001:db8::5".parse().unwrap(),
        entries.first().copied().unwrap_or([192, 0, 2, 1].into()),
    ];
    for entry in &entries {
        assert_eq!(is_internal(*entry), is_internal(canonical(*entry)));
    }
    for peer in peers {
        for forwarding in [false, true] {
            let expected = if proxies.is_empty() {
                is_internal(peer)
            } else if proxies.contains(peer) {
                !names_a_client
            } else {
                forwarding
            };
            assert_eq!(
                unlisted_proxy(peer, &fields, &proxies, forwarding),
                expected
            );
        }
        let client = canonical(client_address(peer, &fields, &proxies));
        if !proxies.contains(peer) {
            assert_eq!(client, canonical(peer));
            continue;
        }
        assert!(client == canonical(peer) || entries.contains(&client));
        assert_eq!(Bucket::of(client), Bucket::of(canonical(client)));
        if names_a_client {
            assert!(!proxies.contains(client));
        }
    }
});
