//! Known attack inputs, collected from path-traversal, archive-extraction and
//! homograph write-ups. Every entry must stay rejected; add one for every bug or
//! fuzz finding (the fuzz seeds in `fuzz/seeds/` carry the same inputs).

use stuffcloud_core::{SafeRelPath, Subdomain};

const PATH_ATTACKS: &[&str] = &[
    // Plain traversal
    "..",
    "../",
    "../../../../etc/passwd",
    "a/../../b",
    "a/b/../../../c",
    "./../x",
    // Absolute and UNC
    "/etc/passwd",
    "//etc/passwd",
    "/",
    "\\\\server\\share\\x",
    "\\\\?\\C:\\x",
    "\\\\.\\pipe\\x",
    // Windows separators and drives
    "..\\..\\windows\\win.ini",
    "a\\..\\..\\b",
    "C:\\x",
    "C:x",
    "c:/x",
    "file.txt::$DATA",
    "file.txt:stream",
    // Separators and dots with padding (stripped by Windows)
    "... /x",
    ".. /x",
    "x/..  /y",
    "x/. /y",
    "dir./x",
    "x.",
    " x",
    // NUL and other control characters (truncation tricks)
    "index.html\0.png",
    "a\0/../b",
    "a\n/b",
    "a\r",
    "\u{85}x",
    // Hidden and well-known
    ".well-known/acme-challenge/token",
    ".git/HEAD",
    ".env",
    "a/.htpasswd",
    ".DS_Store",
    // Bidi and invisible spoofing
    "invoice\u{202e}fdp.exe",
    "a\u{200b}b",
    "\u{feff}index.html",
    "x\u{2066}y",
    "x\u{e0041}y",
    "index\u{00a0}.html",
    "index\u{3000}.html",
    // Windows devices
    "con",
    "CON.html",
    "aux.txt",
    "nul",
    "com1.log",
    "lpt\u{b9}",
    "conin$",
    "sub/prn.txt",
    "con.d/x",
    // Encoded traversal stays harmless as a literal name, but its combinations
    // with real separators do not
    "%2e%2e/..",
    "..%2f/../x",
    // Overlong
    "a/b//c",
    "trailing/",
];

const PATHS_THAT_STAY_ALLOWED: &[&str] = &[
    // Literal names that only look like attacks: no decoding happens anywhere.
    "%2e%2e",
    "%2e%2e%2fetc%2fpasswd",
    "a..b",
    "a.b.c",
    "x/y.z",
    "console",
    "lpt10",
];

const SUBDOMAIN_ATTACKS: &[&str] = &[
    "xn--80ak6aa92e", // Punycode homograph
    "xn--abc",
    "\u{0430}pple",  // Cyrillic a
    "app\u{200b}le", // zero-width space
    "www",
    "WWW",
    "wpad",
    "autodiscover",
    "mta-sts",
    "openpgpkey",
    "a.b",
    "a_b",
    "-ab",
    "ab-",
    "",
    "ab",
    "localhost",
    "*",
    "a*b",
    "@",
    "a b",
    "a\0b",
];

#[test]
fn path_attacks_are_rejected() {
    for input in PATH_ATTACKS {
        assert!(
            SafeRelPath::parse(input).is_err(),
            "accepted attack path {input:?}"
        );
    }
}

#[test]
fn look_alike_literals_stay_allowed() {
    for input in PATHS_THAT_STAY_ALLOWED {
        assert_eq!(
            SafeRelPath::parse(input).map(|p| p.as_str().to_owned()),
            Ok((*input).to_owned()),
            "{input:?}"
        );
    }
}

#[test]
fn subdomain_attacks_are_rejected() {
    for input in SUBDOMAIN_ATTACKS {
        assert!(
            Subdomain::parse(input).is_err(),
            "accepted attack subdomain {input:?}"
        );
    }
}

/// Hostile `If-Match` / `If-None-Match` values: header injection, smuggled quotes and
/// separators, look-alike characters, wildcards mixed into lists.
const ENTITY_TAG_ATTACKS: &[&str] = &[
    "\"a\"\r\nX-Injected: 1",
    "\"a\"\nX-Injected: 1",
    "\"a\0\"",
    "\"a\" \"b\"",
    "\"a\"\"b\"",
    "\u{201c}a\u{201d}",
    "W/\u{201c}a\u{201d}",
    "*, \"a\"",
    "\"a\", *",
    "**",
    "w/\"a\"",
    "W/W/\"a\"",
    "\"a\\\"b\"",
    "\"",
    "\"\"\"",
    "\"a b\"",
    "\"\u{7f}\"",
    "\"\u{a0}\"",
];

#[test]
fn entity_tag_attacks_are_rejected() {
    for input in ENTITY_TAG_ATTACKS {
        assert!(
            stuffcloud_core::etag::Condition::parse(input).is_err(),
            "accepted attack entity tag list {input:?}"
        );
    }
}

/// Query strings that must never be read as a dry run being off by accident, nor as one
/// being on.
const WRITE_QUERY_ATTACKS: &[&str] = &[
    "dryrun=true",
    "dry-run=true",
    "DRY_RUN=true",
    "dry_run=TRUE",
    "dry_run=1",
    "dry_run=true&dry_run=false",
    "dry_run=false&dry_run=true",
    "dry_run=true;x=1",
    "dry_run=true%00",
    "dry_run=%74rue",
    "dry%5Frun=true",
    "dry_run[]=true",
    "dry_run",
];

#[test]
fn write_query_attacks_are_rejected() {
    for input in WRITE_QUERY_ATTACKS {
        assert!(
            stuffcloud_core::query::WriteQuery::parse(Some(input)).is_err(),
            "accepted attack query {input:?}"
        );
    }
}

/// #299: the flags that make "log out everywhere" revoke the API tokens or end the edit links too must never be read
/// as set by a misspelling, an odd spelling or a repeat, and never as unset by one either: a
/// caller that did not get exactly what it asked for gets an error instead.
const SESSIONS_QUERY_ATTACKS: &[&str] = &[
    "revoke_token=true",
    "revoke-tokens=true",
    "REVOKE_TOKENS=true",
    "revoke_tokens=TRUE",
    "revoke_tokens=1",
    "revoke_tokens=yes",
    "revoke_tokens=true&revoke_tokens=false",
    "revoke_tokens=false&revoke_tokens=true",
    "revoke_tokens=true;x=1",
    "revoke_tokens=%74rue",
    "revoke%5Ftokens=true",
    "revoke_tokens[]=true",
    "revoke_tokens",
    "dry_run=true",
    "revoke_tokens=true&dry_run=true",
    "end_edit_link=true",
    "end_edit_links=1",
    "end_edit_links",
    "end_edit_links=true&end_edit_links=false",
    "revoke_tokens=true&end_edit_links=yes",
];

#[test]
fn sessions_query_attacks_are_rejected() {
    for input in SESSIONS_QUERY_ATTACKS {
        assert!(
            stuffcloud_core::query::SessionsQuery::parse(Some(input)).is_err(),
            "accepted attack query {input:?}"
        );
    }
}

/// Fuzz finding (`write_query`, 2026-11-19): a refused parameter made of control characters
/// was escaped in the message after it had been clipped, so the message grew far beyond its
/// bound. Seed: `fuzz/seeds/write_query/seed-07`.
#[test]
fn query_errors_stay_short_for_control_characters() {
    for input in [
        "\u{1}".repeat(200),
        format!("dry_run={}", "\u{7f}".repeat(200)),
        format!("{}=true", "\u{202e}".repeat(100)),
    ] {
        let message = stuffcloud_core::query::WriteQuery::parse(Some(&input))
            .unwrap_err()
            .to_string();
        assert!(message.len() < 300, "{} bytes: {message}", message.len());
    }
}

/// `Origin` values that must never count as the app origin `https://app.example.com`: lookalike
/// hosts, user information, paths, whitespace, encodings and opaque origins (ADR 0009, CSRF).
const ORIGIN_ATTACKS: &[&str] = &[
    "null",
    "NULL",
    "",
    " https://app.example.com",
    "https://app.example.com ",
    "https://app.example.com\t",
    "https://app.example.com.",
    "https://app.example.com.site.example.com",
    "https://site.example.com",
    "https://app-example.com",
    "https://app.example.com@site.example.com",
    "https://site.example.com@app.example.com",
    "https://site.example.com/https://app.example.com",
    "https://app.example.com/",
    "https://app.example.com:443/",
    "https://app.example.com:0443x",
    "https://app.example.com:0443",
    "https://app.example.com:00443",
    "https://app.example.com%2f",
    "https://app%2eexample.com",
    "https://xn--pp-8ka.example.com",
    "http://app.example.com",
    "https://app.example.com:8443",
    "https://app.example.com:443:443",
    "https://app\u{2024}example.com",
    "https://\u{430}pp.example.com",
    "https://app.example.com\0",
    "https://app.example.com\r\nx: y",
    "ws://app.example.com",
    "//app.example.com",
    "app.example.com",
];

#[test]
fn origin_attacks_are_not_the_app_origin() {
    use stuffcloud_core::csrf::Origin;
    let app = Origin::parse(b"https://app.example.com").unwrap();
    for input in ORIGIN_ATTACKS {
        assert_ne!(
            Origin::parse(input.as_bytes()).as_ref(),
            Ok(&app),
            "{input:?} counted as the app origin"
        );
    }
}

/// `Cookie` headers in which a hosted site on the same registrable domain tries to plant or
/// shadow the session cookie `__Host-stuffcloud-session` (cookie tossing, ADR 0009). None of
/// them may yield a session value.
const COOKIE_TOSSING: &[&str] = &[
    "stuffcloud-session=0000000000000000000000000000000000000000000000000000000000000000",
    "__host-stuffcloud-session=0000000000000000000000000000000000000000000000000000000000000000",
    "__HOST-stuffcloud-session=0000000000000000000000000000000000000000000000000000000000000000",
    "__Secure-stuffcloud-session=0000000000000000000000000000000000000000000000000000000000000000",
    "__Host-stuffcloud-session=1111111111111111111111111111111111111111111111111111111111111111; __Host-stuffcloud-session=0000000000000000000000000000000000000000000000000000000000000000",
    "=__Host-stuffcloud-session=0000000000000000000000000000000000000000000000000000000000000000",
    "__Host-stuffcloud-session",
    "__Host-stuffcloud-sessionx=0000000000000000000000000000000000000000000000000000000000000000",
    "x__Host-stuffcloud-session=0000000000000000000000000000000000000000000000000000000000000000",
];

#[test]
fn tossed_cookies_yield_no_session() {
    use stuffcloud_core::cookie::lookup;
    for input in COOKIE_TOSSING {
        assert_eq!(
            lookup([input.as_bytes()], "__Host-stuffcloud-session").value(),
            None,
            "{input:?} yielded a session value"
        );
    }
}

/// Token texts that must not parse: other cases, padding, encodings and lengths.
const TOKEN_ATTACKS: &[&str] = &[
    "",
    "00",
    "000000000000000000000000000000000000000000000000000000000000000",
    "00000000000000000000000000000000000000000000000000000000000000000",
    "000000000000000000000000000000000000000000000000000000000000000A",
    " 000000000000000000000000000000000000000000000000000000000000000",
    "000000000000000000000000000000000000000000000000000000000000000 ",
    "\"00000000000000000000000000000000000000000000000000000000000000\"",
    "%30000000000000000000000000000000000000000000000000000000000000",
    "0x00000000000000000000000000000000000000000000000000000000000000",
    "00000000000000000000000000000000000000000000000000000000000000\u{0}0",
];

#[test]
fn token_attacks_are_rejected() {
    for input in TOKEN_ATTACKS {
        assert!(
            stuffcloud_core::token::Token::parse(input.as_bytes()).is_err(),
            "accepted attack token {input:?}"
        );
    }
}

/// `Authorization` headers a browser or a proxy may attach to a cross-site request on its own, or
/// that look like a token without being one (#134). None of them may count as a bearer token,
/// because only a bearer token switches the cookie and CSRF rules off.
const NOT_A_BEARER: &[&str] = &[
    "Basic dXNlcjpwYXNz",
    "basic dXNlcjpwYXNz",
    "Digest username=\"a\", realm=\"r\"",
    "Negotiate YIIBsw==",
    "NTLM TlRMTVNTUAABAAAA",
    "AWS4-HMAC-SHA256 Credential=a",
    "Bearers abc",
    " Bearer abc",
    "Bearer	abc",
    "Bearer",
    "Bearer ",
    "Bearer  abc",
    "Bearer abc def",
    "Bearer abc, Basic dXNlcjpwYXNz",
    "Bearer \"abc\"",
    "Bearer a=b",
    "",
];

#[test]
fn only_a_well_formed_bearer_header_is_a_bearer() {
    use stuffcloud_core::authorization::{Authorization, classify};
    for value in NOT_A_BEARER {
        assert!(
            !matches!(classify(&[value.as_bytes()]), Authorization::Bearer(_)),
            "{value:?} counted as a bearer token"
        );
    }
    assert!(matches!(
        classify(&[b"Bearer abc"]),
        Authorization::Bearer(b"abc")
    ));
    // A second field next to a real token is refused as a whole.
    assert_eq!(
        classify(&[b"Bearer abc", b"Basic dXNlcjpwYXNz"]),
        Authorization::Malformed
    );
}

/// Scope texts that must never be accepted: a scope is exactly `<area>:<read|write>`, in lower
/// case, with a known area. Wildcards, padding, other cases and extra segments would let a
/// client name a scope the policy does not know and still be taken for a valid one.
const NOT_A_SCOPE: &[&str] = &[
    "",
    "*",
    "*:*",
    "*:write",
    "admin:*:write",
    "admin:write",
    "admin:*",
    "admin",
    "admin:",
    "admin::write",
    "sites",
    "sites:",
    ":read",
    ":",
    "::",
    "sites:read:write",
    "sites:read:",
    "sites:admin",
    "sites:delete",
    "sites:READ",
    "Sites:read",
    "ADMIN:ZONES:WRITE",
    " sites:read",
    "sites:read ",
    "sites: read",
    "sites:read\n",
    "sites:read\0",
    "sites:read,tokens:read",
    "sites:read tokens:read",
    "sites\u{ff1a}read",
    "s\u{131}tes:read",
    "admin:zones:write:extra",
    "admin:zone:write",
    "admin:users:write/../zones",
    "moderation",
    "moderator:write",
];

#[test]
fn only_exactly_area_and_level_is_a_scope() {
    use stuffcloud_core::scope::{Permission, Scopes};
    for text in NOT_A_SCOPE {
        assert!(
            Permission::parse(text).is_err(),
            "{text:?} counted as a scope"
        );
        assert!(
            Scopes::parse([*text]).is_err(),
            "{text:?} counted as a scope"
        );
        // One bad scope spoils the whole list, wherever it stands.
        assert!(Scopes::parse(["sites:read", text]).is_err());
        assert!(Scopes::parse([text, "sites:read"]).is_err());
    }
}

/// A token created by a token holds at most what its creator holds, however the scopes are
/// spelled: a `write` scope covers the `read` of its own area and nothing of another area.
#[test]
fn a_token_cannot_mint_more_than_it_holds() {
    use stuffcloud_core::api_token::within_issuer;
    use stuffcloud_core::scope::Scopes;
    let parent = Scopes::parse(["sites:read", "admin:zones:write"]).unwrap();
    let may = |requested: &[&str]| {
        let child = Scopes::parse(requested.iter().copied()).unwrap();
        within_issuer(&parent, None, &child, None)
    };
    for wider in [
        &["sites:write"][..],
        &["admin:users:read"],
        &["admin:zones:write", "admin:settings:read"],
        &["tokens:read"],
        &["admin:tokens:write"],
    ] {
        assert!(!may(wider), "{wider:?}");
    }
    assert!(may(&["admin:zones:read", "sites:read"]));
}

/// An admin scope on a token whose owner is no admin (any more) grants nothing: the role is
/// read at every request, never copied into the token.
#[test]
fn an_admin_scope_without_an_admin_owner_grants_nothing() {
    use stuffcloud_core::policy::{Account, Subject, effective};
    use stuffcloud_core::scope::{Permission, Scopes};
    use stuffcloud_core::session::{Role, UserKind};
    let scopes = Scopes::of(Permission::all());
    for role in [Role::User, Role::Moderator] {
        let owner = Account {
            login: "former-admin",
            kind: UserKind::Person,
            role,
        };
        let granted = effective(&Subject::Token {
            owner,
            scopes: &scopes,
        });
        for permission in granted {
            assert!(
                !permission.to_string().starts_with("admin:zones")
                    && !permission.to_string().starts_with("admin:users")
                    && !permission.to_string().starts_with("admin:settings")
                    && !permission.to_string().starts_with("admin:tokens"),
                "{role:?} holds {permission}"
            );
        }
    }
}

/// Login names that impersonate another account: homographs, bidi controls, invisible
/// characters, case variants, NUL truncation and path tricks (A-03). Every one is refused,
/// none is folded into an existing name.
const LOGIN_ATTACKS: &[&str] = &[
    "\u{430}dmin",
    "admin\u{202e}",
    "\u{200b}admin",
    "admin\u{feff}",
    "ADMIN",
    "Admin",
    "admin\0",
    "admin\0x",
    "../admin",
    "admin/",
    "admin ",
    " admin",
    "admin\t",
    "admin@",
    "ad\u{0301}min",
    "ａｄｍｉｎ",
];

#[test]
fn impersonating_login_names_are_refused() {
    for attack in LOGIN_ATTACKS {
        assert!(
            stuffcloud_core::account::Login::parse(attack).is_err(),
            "{attack:?}"
        );
    }
}

/// E-mail addresses that smuggle something past a mail parser or a comparison: header
/// injection, NUL, quoted local parts, IP literals, non-ASCII homographs (A-03).
const EMAIL_ATTACKS: &[&str] = &[
    "a@example.com\r\nBcc: x@example.com",
    "a@example.com\nX: y",
    "a@example.com\0",
    "\"a b\"@example.com",
    "a@[192.0.2.1]",
    "a@ex\u{430}mple.com",
    "a@example.com,b@example.com",
    "a@example.com b@example.com",
    "<a@example.com>",
    "a@example.com.",
    "a@-example.com",
];

#[test]
fn smuggling_e_mail_addresses_are_refused() {
    for attack in EMAIL_ATTACKS {
        assert!(
            stuffcloud_core::account::Email::parse(attack).is_err(),
            "{attack:?}"
        );
    }
}

/// #145: a burst of parallel login attempts all passed the throttle before the first failure
/// was counted. With the attempts still being checked counted as failures, a key gets exactly
/// `free + 1` checks, whatever arrives at the same instant.
#[test]
fn a_burst_of_parallel_attempts_is_not_checked_beyond_the_free_failures() {
    use stuffcloud_core::throttle::{Failures, Rule};
    let rule = Rule {
        free: 10,
        base_ms: 1000,
        max_ms: 900_000,
        window_ms: 3_600_000,
    };
    let admitted = (0..2000_u32)
        .take_while(|running| {
            rule.wait_in_flight(Failures::default(), *running, 0)
                .is_none()
        })
        .count();
    assert_eq!(admitted, 11);
    // Even after the wait of the counted failures, only one runs at a time.
    let counted = Failures {
        count: 11,
        last_at: 0,
    };
    assert_eq!(rule.wait_in_flight(counted, 0, 1000), None);
    assert_eq!(rule.wait_in_flight(counted, 1, 1000), Some(2000));
}

/// #146: behind Caddy without a proxy list every client had the proxy's address. Such peers
/// (the addresses Docker, Podman and LXC bridges hand out, and loopback) are recognised as
/// unlisted proxies; a public peer without a list and a listed one that names its client are
/// taken at their word.
#[test]
fn proxy_peers_without_a_list_are_recognised() {
    use std::net::IpAddr;
    use stuffcloud_core::client_ip::{ProxyList, unlisted_proxy};
    let none = ProxyList::default();
    let client: [&[u8]; 1] = [b"203.0.113.9"];
    for peer in [
        "172.17.0.2",
        "172.18.0.3",
        "10.88.0.5",
        "10.0.3.10",
        "127.0.0.1",
        "::1",
        "fd00::2",
    ] {
        assert!(
            unlisted_proxy(peer.parse::<IpAddr>().unwrap(), &client, &none, true),
            "{peer}"
        );
    }
    assert!(!unlisted_proxy(
        "203.0.113.5".parse().unwrap(),
        &client,
        &none,
        true
    ));
    let listed = ProxyList::parse("172.18.0.0/16").unwrap();
    assert!(!unlisted_proxy(
        "172.18.0.3".parse().unwrap(),
        &client,
        &listed,
        true
    ));
}

/// #307: with a list that misses the proxy's current address (the container got another
/// address, a request came over IPv6, a second proxy) every client shared one bucket with
/// exemptions on and nothing was logged. A peer off the list that forwards is an unlisted proxy
/// too; without forwarding headers it is a client. #327: also when its address is a public one.
#[test]
fn a_proxy_missing_from_a_non_empty_list_is_recognised() {
    use std::net::IpAddr;
    use stuffcloud_core::client_ip::{ProxyList, unlisted_proxy};
    let listed = ProxyList::parse("172.18.0.2").unwrap();
    let client: [&[u8]; 1] = [b"203.0.113.9"];
    for moved in [
        "172.18.0.3",
        "172.19.0.2",
        "fd00::2",
        "::1",
        "10.88.0.5",
        "203.0.113.5",
        "2001:db8::5",
    ] {
        let peer = moved.parse::<IpAddr>().unwrap();
        assert!(unlisted_proxy(peer, &client, &listed, true), "{moved}");
        assert!(!unlisted_proxy(peer, &[], &listed, false), "{moved}");
    }
    assert!(!unlisted_proxy(
        "172.18.0.2".parse().unwrap(),
        &client,
        &listed,
        true
    ));
}

/// #327: two set-ups in which a *listed* peer still stood for every client: it sends no usable
/// `X-Forwarded-For`, or an unlisted proxy sits in front of it. Both kept the exemption on and
/// logged nothing.
#[test]
fn a_listed_proxy_that_names_no_client_is_recognised() {
    use std::net::IpAddr;
    use stuffcloud_core::client_ip::{ProxyList, client_address, unlisted_proxy};
    let listed = ProxyList::parse("172.18.0.2, 192.0.2.10").unwrap();
    let peer = "172.18.0.2".parse::<IpAddr>().unwrap();
    let cases: [(&[&[u8]], &str); 5] = [
        (&[], "172.18.0.2"),
        (&[b"unknown"], "172.18.0.2"),
        (&[b"192.0.2.10"], "192.0.2.10"),
        (&[b"203.0.113.9, 198.51.100.7"], "198.51.100.7"),
        (
            &[b"203.0.113.9", b"198.51.100.7, 192.0.2.10"],
            "198.51.100.7",
        ),
    ];
    for (fields, shared) in cases {
        assert_eq!(
            client_address(peer, fields, &listed),
            shared.parse::<IpAddr>().unwrap()
        );
        assert!(unlisted_proxy(peer, fields, &listed, true), "{fields:?}");
    }
    assert!(!unlisted_proxy(
        peer,
        &[b"203.0.113.9, 192.0.2.10"],
        &listed,
        true
    ));
}

/// #152, found by the fuzz target `smtp_settings` (its seed-29): a password may hold characters that
/// a name may not, such as a byte order mark. It is stored as it was sent, never trimmed; only a
/// control character is refused.
#[test]
fn a_stored_password_keeps_its_invisible_characters() {
    use stuffcloud_core::body::parse_writable;
    use stuffcloud_core::secret::SecretField;
    use stuffcloud_core::smtp::Smtp;

    let body = |password: &str| {
        serde_json::json!({
            "host": "smtp.example.com",
            "port": 587,
            "security": "starttls",
            "username": "sfcloud",
            "password": { "value": password },
            "from": "noreply@example.com",
            "from_name": "stuffcloud",
        })
        .to_string()
    };
    for password in ["\u{feff}hunter2^n", "a\u{200b}b", "a\u{2028}b", " a "] {
        let smtp: Smtp = parse_writable(body(password).as_bytes()).unwrap();
        let Some(SecretField::Value(value)) = &smtp.password else {
            panic!("the password is no value");
        };
        assert_eq!(value.expose(), password);
    }
    assert!(parse_writable::<Smtp>(body("\u{feff}hunter2\n").as_bytes()).is_err());
}

/// A-10: header and protocol injection through the `smtp` settings. Every entry must stay
/// refused in the field it targets (the same strings are seeds of the `smtp_settings` fuzz
/// target).
#[test]
fn smtp_settings_injection_attempts_stay_refused() {
    use stuffcloud_core::body::Writable;
    use stuffcloud_core::secret::SecretField;
    use stuffcloud_core::smtp::{SecretRef, Smtp, SmtpSecurity};

    fn base() -> Smtp {
        Smtp {
            host: "smtp.example.com".to_owned(),
            port: 587,
            security: SmtpSecurity::Starttls,
            username: Some("stuffcloud".to_owned()),
            password: Some(SecretField::Ref(SecretRef {
                name: "STUFFCLOUD_SECRET_SMTP".to_owned(),
            })),
            from: "noreply@example.com".to_owned(),
            from_name: Some("stuffcloud".to_owned()),
        }
    }
    let hosts = [
        "smtp.example.com\r\nRCPT TO:<victim@example.net>",
        "smtp.example.com\nQUIT",
        "smtp.example.com:25",
        "smtp.example.com/../x",
        "user@smtp.example.com",
        "[::1]",
        "smtp.example.com\0.evil.example",
        "smtp.ex\u{e4}mple.com",
        "",
    ];
    for host in hosts {
        let mut smtp = base();
        smtp.host = host.to_owned();
        let errors = smtp.validate();
        assert_eq!(errors.len(), 1, "{host:?}");
        assert_eq!(errors[0].pointer.as_str(), "/host");
    }
    let names = [
        "x\r\nBcc: victim@example.net",
        "x\nBcc: victim@example.net",
        "Bob <victim@example.net>",
        "x\"; Bcc: victim@example.net; \"",
        "x\\\r\ny",
        "x\u{85}y",
        "x\u{2028}Bcc: victim@example.net",
        "\0",
    ];
    for name in names {
        let mut smtp = base();
        smtp.from_name = Some(name.to_owned());
        let errors = smtp.validate();
        assert_eq!(errors.len(), 1, "{name:?}");
        assert_eq!(errors[0].pointer.as_str(), "/from_name");
    }
    let senders = [
        "noreply@example.com\r\nBcc: victim@example.net",
        "noreply@example.com>\r\nBcc: victim@example.net",
        "<noreply@example.com>",
        "noreply@example.com, victim@example.net",
        "\"noreply\"@example.com",
        "noreply@example.com\0",
    ];
    for from in senders {
        let mut smtp = base();
        smtp.from = from.to_owned();
        let errors = smtp.validate();
        assert_eq!(errors.len(), 1, "{from:?}");
        assert_eq!(errors[0].pointer.as_str(), "/from");
    }
    // A reference names a variable of the secrets, never another variable of the process.
    for reference in [
        "PATH",
        "HOME",
        "STUFFCLOUD_SECRETS_KEY_FILE",
        "STUFFCLOUD_SECRETS_KEY",
        "STUFFCLOUD_BOOTSTRAP_ADMIN_PASSWORD",
        "STUFFCLOUD_SECRET_SMTP\nPATH",
        "STUFFCLOUD_SECRET_../etc/passwd",
        "stuffcloud_secret_smtp",
    ] {
        let mut smtp = base();
        smtp.password = Some(SecretField::Ref(SecretRef {
            name: reference.to_owned(),
        }));
        let errors = smtp.validate();
        assert_eq!(errors.len(), 1, "{reference:?}");
        assert_eq!(errors[0].pointer.as_str(), "/password/ref");
    }
    // Credentials never go over a plain connection.
    let mut smtp = base();
    smtp.security = SmtpSecurity::None;
    assert!(
        smtp.validate()
            .iter()
            .any(|e| e.pointer.as_str() == "/security")
    );
}

/// A-10, #152: a secret in a field of the wrong shape, or one that cannot be stored, is never
/// echoed in the error.
#[test]
fn a_secret_value_is_never_echoed_in_a_field_error() {
    use stuffcloud_core::body::{BodyError, parse_writable};
    use stuffcloud_core::smtp::Smtp;
    for member in [
        r#""hunter2""#,
        r#"{"value":"hunter2\n"}"#,
        r#"{"value":{"value":"hunter2"}}"#,
        r#"{"stored":"hunter2"}"#,
        r#"{"stored":true,"value":"hunter2"}"#,
        r#"{"ref":"STUFFCLOUD_SECRET_SMTP","value":"hunter2"}"#,
        r#"["hunter2"]"#,
        r#"{"ref":{"value":"hunter2"}}"#,
    ] {
        let body = format!(
            r#"{{"host":"smtp.example.com","port":587,"security":"starttls","username":"u","password":{member},"from":"noreply@example.com","from_name":null}}"#
        );
        match parse_writable::<Smtp>(body.as_bytes()) {
            Err(BodyError::Invalid(errors)) => {
                assert!(
                    errors.iter().all(|e| !e.detail.contains("hunter2")),
                    "{member}: {errors:?}"
                );
            }
            other => panic!("{member}: {other:?}"),
        }
    }
}

/// A-05: texts that must never pass for a code, a recovery code or a secret: look-alike digits
/// (Arabic-Indic, full width), signs, separators that are not spaces, control characters, hex,
/// padding, a long input.
#[test]
fn second_factor_look_alikes_stay_refused() {
    use stuffcloud_core::recovery::RecoveryCode;
    use stuffcloud_core::second_factor::SecondFactor;
    use stuffcloud_core::totp::{Code, Secret};
    let not_codes = [
        "",
        "12345",
        "1234567",
        "+12345",
        "-12345",
        "1e5000",
        "0x1234",
        "12.456",
        "12\t456",
        "12\n456",
        "123456\n",
        "123456\0",
        "\u{0661}\u{0662}\u{0663}\u{0664}\u{0665}\u{0666}",
        "\u{ff11}\u{ff12}\u{ff13}\u{ff14}\u{ff15}\u{ff16}",
        "１２３４５６",
        "12 34 56 78",
        "123456789012345678901234567890",
    ];
    for text in not_codes {
        assert!(Code::parse(text).is_err(), "{text:?}");
    }
    let not_recovery = [
        "",
        "AAAA-AAAA-AAAA-AAA",
        "AAAA-AAAA-AAAA-AAAAA",
        // The digits 0, 1, 8 and 9 are not in the alphabet.
        "AAAA-AAAA-AAAA-AAA0",
        "AAAA-AAAA-AAAA-AAA1",
        "AAAA-AAAA-AAAA-AAA8",
        "AAAA-AAAA-AAAA-AAA9",
        "AAAA=AAAA=AAAA=AAAA",
        "AAAA_AAAA_AAAA_AAAA",
        "AAAA\tAAAA\tAAAA\tAAAA",
        "AAAA-AAAA-AAAA-AAAA\n",
        "ÀAAA-AAAA-AAAA-AAAA",
        "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA",
    ];
    for text in not_recovery {
        assert!(RecoveryCode::parse(text).is_err(), "{text:?}");
        assert!(SecondFactor::parse(text).is_err(), "{text:?}");
    }
    let not_secrets = [
        "",
        "gezdgnbvgy3tqojqgezdgnbvgy3tqojq",
        "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJ",
        "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQA",
        "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJ=",
        "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJ0",
        "GEZDGNBVGY3TQOJQ GEZDGNBVGY3TQOJQ",
    ];
    for (index, text) in not_secrets.into_iter().enumerate() {
        assert!(Secret::parse(text).is_err(), "look-alike number {index}");
    }
}

/// A-05: an issuer or account name cannot add a parameter, end the label or break the URI
/// (the provisioning URI is shown as a QR code and typed into authenticator apps).
#[test]
fn provisioning_uri_injection_attempts_stay_encoded() {
    use stuffcloud_core::totp::{Secret, provisioning_uri};
    let secret = Secret::from_bytes([1; 20]);
    for name in [
        "evil&secret=AAAAAAAAAAAAAAAA",
        "evil#fragment",
        "a b",
        "a:b",
        "a/b?c=d",
        "line\r\nbreak",
        "%0d%0a",
        "\u{202e}rtl",
        "\0",
        "ünï",
    ] {
        for (issuer, account) in [(name, "alice"), ("app.example.com", name), (name, name)] {
            let uri = provisioning_uri(issuer, account, &secret);
            assert!(uri.is_ascii(), "{uri}");
            assert!(!uri.contains([' ', '\r', '\n', '\0', '#']), "{uri}");
            let (label, query) = uri.split_once('?').unwrap();
            assert_eq!(label.matches(':').count(), 2, "{uri}");
            assert_eq!(query.matches('?').count(), 0, "{uri}");
            assert_eq!(query.split('&').count(), 5, "{uri}");
            assert_eq!(query.matches("secret=").count(), 1, "{uri}");
        }
    }
}

/// A-05: a code is accepted once, for the step it was made for or the neighbours, never for the
/// steps before the last accepted one (a replay in the same or an earlier window).
#[test]
fn a_totp_code_is_never_accepted_twice() {
    use stuffcloud_core::totp::{Secret, code_at, step_at, verify};
    let secret = Secret::from_bytes(*b"12345678901234567890");
    let now = 1_763_510_400_i64;
    let step = step_at(now);
    let code = code_at(&secret, u64::try_from(step).unwrap());
    let accepted = verify(&secret, now, code, None);
    assert_eq!(accepted, Some(step));
    // The same code, in the same window and in the next two: refused once the step is recorded.
    for later in [now, now + 30, now + 60] {
        assert_eq!(verify(&secret, later, code, accepted), None, "{later}");
    }
    // A code of an earlier step than the last accepted one is refused, though inside the window.
    let earlier = code_at(&secret, u64::try_from(step - 1).unwrap());
    assert_eq!(verify(&secret, now, earlier, accepted), None);
}

/// A-05: step-up is for browser sessions that are fresh; a token never passes, whatever its
/// scopes, and a stale session is told so only when it had the permission anyway.
#[test]
fn step_up_never_admits_a_token_or_a_stale_session() {
    use stuffcloud_core::policy::{Account, Decision, Denial, Requirement, Subject, decide};
    use stuffcloud_core::scope::{Area, Level, Permission, Scopes};
    use stuffcloud_core::session::{Role, UserKind};
    let permission = Permission::new(Area::Account, Level::Write);
    let requirement = Requirement::StepUp(permission);
    let person = |role| Account {
        login: "alice",
        kind: UserKind::Person,
        role,
    };
    let scopes = Scopes::parse(["account:write", "admin:users:write"]).unwrap();
    assert_eq!(
        decide(
            &Subject::Token {
                owner: person(Role::Admin),
                scopes: &scopes
            },
            requirement
        ),
        Decision::Deny(Denial::SessionRequired)
    );
    assert_eq!(
        decide(&Subject::Anonymous, requirement),
        Decision::Deny(Denial::Unauthenticated)
    );
    assert_eq!(
        decide(&Subject::Session(person(Role::User)), requirement),
        Decision::Deny(Denial::StepUpRequired)
    );
    assert_eq!(
        decide(&Subject::FreshSession(person(Role::User)), requirement),
        Decision::Allow
    );
    // A role without the permission is refused as such, fresh or not.
    let admin_only = Requirement::StepUp(Permission::new(Area::AdminUsers, Level::Write));
    for subject in [
        Subject::Session(person(Role::User)),
        Subject::FreshSession(person(Role::User)),
    ] {
        assert_eq!(
            decide(&subject, admin_only),
            Decision::Deny(Denial::InsufficientRole)
        );
    }
    // A service account has no session at all.
    let service = Account {
        login: "robot",
        kind: UserKind::Service,
        role: Role::Admin,
    };
    assert_eq!(
        decide(&Subject::FreshSession(service), requirement),
        Decision::Deny(Denial::ServiceSession)
    );
}

/// A-05, #283: slow guessing of the second factor is not forgotten. The wrong codes in a row
/// pause the authenticator app for waits that double up to six hours and lock it at 20; no
/// amount of time, however long after the last wrong code, brings a locked app back, and the
/// count stops at the lock (a recovery code is what unlocks it, in `db`).
#[test]
fn slow_guessing_of_the_second_factor_ends_in_a_lock_that_time_does_not_lift() {
    use stuffcloud_core::second_factor::{
        FailureAlert, LOCK_AFTER_FAILURES, Standing, alert, next_failures, standing,
    };
    const MINUTE: i64 = 60_000;
    const HOUR: i64 = 60 * MINUTE;
    const AT: i64 = 1_763_510_400_000;
    // The first wait is a minute after the sixth wrong code, then it doubles to the cap.
    assert_eq!(standing(5, AT, AT), Standing::Open);
    assert_eq!(standing(6, AT, AT), Standing::Paused { wait_ms: MINUTE });
    assert_eq!(
        standing(7, AT, AT),
        Standing::Paused {
            wait_ms: 2 * MINUTE
        }
    );
    assert_eq!(
        standing(14, AT, AT),
        Standing::Paused {
            wait_ms: 256 * MINUTE
        }
    );
    for failures in 15..LOCK_AFTER_FAILURES {
        assert_eq!(
            standing(failures, AT, AT),
            Standing::Paused { wait_ms: 6 * HOUR }
        );
        assert_eq!(standing(failures, AT, AT + 6 * HOUR), Standing::Open);
    }
    // 20 wrong codes in a row lock it for good: a day, a year, a century later.
    for now in [
        AT,
        AT + HOUR,
        AT + 24 * HOUR,
        AT + 366 * 24 * HOUR,
        AT + 36_500 * 24 * HOUR,
    ] {
        assert_eq!(standing(LOCK_AFTER_FAILURES, AT, now), Standing::Locked);
    }
    // The count never passes the lock, so a stored value cannot run away.
    assert_eq!(next_failures(LOCK_AFTER_FAILURES), LOCK_AFTER_FAILURES);
    assert_eq!(next_failures(u32::MAX), LOCK_AFTER_FAILURES);
    // The owner is told once per crossing, not once per guess.
    assert_eq!(alert(5, 6), Some(FailureAlert::Paused));
    assert_eq!(alert(19, 20), Some(FailureAlert::Locked));
    assert_eq!(alert(20, 20), None);
}

/// A-05, #284: an authenticator that was started and never confirmed does not wait for ever. A
/// secret that nobody confirmed, in a session nobody watches any more, stops being confirmable
/// 15 minutes after it was issued, to the millisecond, and a small correction of the clock does not
/// end it early. One that was started while the clock ran far ahead is over (#43).
#[test]
fn a_pending_authenticator_that_nobody_confirms_runs_out() {
    use stuffcloud_core::second_factor::{
        PENDING_TOTP_TTL_MS, pending_totp_expired, pending_totp_expires_at,
    };
    const AT: i64 = 1_763_510_400_000;
    assert_eq!(PENDING_TOTP_TTL_MS, 15 * 60_000);
    assert_eq!(pending_totp_expires_at(AT), AT + 900_000);
    assert!(!pending_totp_expired(AT, AT));
    assert!(!pending_totp_expired(AT, AT + 899_999));
    assert!(pending_totp_expired(AT, AT + 900_000));
    assert!(pending_totp_expired(AT, AT + 365 * 24 * 3_600_000));
    assert!(!pending_totp_expired(AT, AT - 1));
    assert!(!pending_totp_expired(AT, AT - 60_000));
    assert!(pending_totp_expired(AT, AT - 60_001));
}

/// A-05, #289: the right second factor of the owner restarts the count of wrong codes in a row,
/// so an attacker who holds the password and waits out the schedule between two logins of the
/// owner got a new budget with every login (3 logins a day: about 40 guesses a day, hourly
/// logins: 11 an hour). The rolling cap does not forget with a right code: whatever the owner's
/// rhythm, no 24 hours hold more than `CAP_WRONG_CODES` checked wrong codes of the app.
#[test]
fn an_owner_who_logs_in_often_does_not_give_a_guesser_a_new_budget() {
    use std::collections::VecDeque;
    use stuffcloud_core::second_factor::{
        CAP_WINDOW_MS, CAP_WRONG_CODES, Standing, in_window, next_failures, standing,
    };
    const MINUTE: i64 = 60_000;
    const HOUR: i64 = 60 * MINUTE;
    const DAY: i64 = 24 * HOUR;
    const AT: i64 = 1_763_510_400_000;
    assert_eq!(CAP_WINDOW_MS, DAY);

    // The attacker guesses at every minute at which the rule lets it; the owner logs in every
    // `rhythm` and every right code starts the consecutive count again. Returns the times of the
    // wrong codes that were checked, with and without the cap.
    let guesses = |rhythm: i64, capped: bool| -> Vec<i64> {
        let end = AT.saturating_add(30 * DAY);
        let mut checked: Vec<i64> = Vec::new();
        let (mut in_a_row, mut last, mut next_login, mut now) = (0_u32, AT, AT, AT);
        while now < end {
            if now >= next_login {
                in_a_row = 0;
                next_login = next_login.saturating_add(rhythm);
            }
            let open = standing(in_a_row, last, now) == Standing::Open;
            // Only the newest ones, as the store reads them. All of them at every minute is work that
            // Miri does not finish in an hour (#372).
            let newest = checked.len().saturating_sub(CAP_WRONG_CODES);
            let held_back = capped && in_window(&checked[newest..], now).wait_ms.is_some();
            if open && !held_back {
                in_a_row = next_failures(in_a_row);
                last = now;
                checked.push(now);
            }
            now = now.saturating_add(MINUTE);
        }
        checked
    };
    // The most checked codes in any 24 hours that end with one of them. `checked` is in ascending
    // order, so one pass is enough (comparing all pairs is also too much for Miri).
    let busiest_day = |checked: &[i64]| -> usize {
        let mut day = VecDeque::new();
        let mut most = 0;
        for at in checked {
            day.push_back(*at);
            while day
                .front()
                .is_some_and(|first| first.saturating_add(DAY) <= *at)
            {
                let _too_old = day.pop_front();
            }
            most = most.max(day.len());
        }
        most
    };
    for rhythm in [HOUR, 8 * HOUR, DAY] {
        let free = guesses(rhythm, false);
        let capped = guesses(rhythm, true);
        assert!(busiest_day(&capped) <= CAP_WRONG_CODES, "{rhythm}");
        // The cap is what binds: without it the owner's logins are a budget of their own.
        assert!(busiest_day(&free) > CAP_WRONG_CODES, "{rhythm}");
        assert!(capped.len() < free.len(), "{rhythm}");
        // Three logins a day: at least 40 guesses a day without the cap, 10 with it.
        if rhythm == 8 * HOUR {
            assert!(busiest_day(&free) >= 40);
            assert_eq!(busiest_day(&capped), CAP_WRONG_CODES);
        }
    }
}

/// Texts that look like an API token secret but are not one (A-08): the bare hex of a session
/// token, other cases, padding, encodings, a truncated or a doubled secret, other vendors'
/// prefixes. None is accepted, and no refusal repeats the text (the same strings are seeds of
/// the `api_token` fuzz target).
const NOT_A_TOKEN_SECRET: &[&str] = &[
    "000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f",
    "000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f0000",
    "SCT_000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f",
    "sct_000102030405060708090A0B0C0D0E0F101112131415161718191a1b1c1d1e1f",
    "sct_000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1",
    "sct_000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f ",
    " sct_000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f",
    "sct_000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1\0",
    "sct%5F000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f",
    "sct_sct_000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f",
    "xyz_000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f",
    "sct_\u{ff10}00102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f",
    "sct_00010203",
    "sct_",
    "",
];

#[test]
fn only_a_well_formed_secret_is_a_token_secret() {
    use stuffcloud_core::api_token::ApiSecret;
    for text in NOT_A_TOKEN_SECRET {
        let error = ApiSecret::parse(text.as_bytes()).expect_err(text);
        if !text.is_empty() {
            assert!(!error.to_string().contains(text), "{text:?}");
        }
    }
    assert!(
        ApiSecret::parse(b"sct_000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f")
            .is_ok()
    );
}

/// Token names that would escape their path segment or impersonate another name.
const TOKEN_NAME_ATTACKS: &[&str] = &[
    "..",
    ".",
    "../admin",
    "a/b",
    "a%2fb",
    "a\\b",
    "CI",
    "ci\u{200b}",
    "ci\0",
    "ci ",
    " ci",
    "\u{441}i",
    "ci\n",
    "-rf",
    "_",
    "a:b",
    "a?b",
    "a#b",
];

#[test]
fn token_names_stay_inside_their_segment() {
    use stuffcloud_core::api_token::TokenName;
    for text in TOKEN_NAME_ATTACKS {
        assert!(TokenName::parse(text).is_err(), "{text:?}");
    }
}

/// Expiry spellings that a lenient parser would accept with another meaning: offsets, a
/// fraction, a leap second, a day that does not exist, lower case, a year before the epoch.
const NOT_A_TOKEN_EXPIRY: &[&str] = &[
    "2030-01-01T00:00:00+01:00",
    "2030-01-01T00:00:00-00:00",
    "2030-01-01T00:00:00.5Z",
    "2030-12-31T23:59:60Z",
    "2030-02-30T00:00:00Z",
    "2030-01-01t00:00:00z",
    "1969-12-31T23:59:59Z",
    "0000-01-01T00:00:00Z",
    "2030-01-01",
    "1893456000",
    "2030-01-01T00:00:00Z\n",
];

#[test]
fn only_one_spelling_of_an_expiry_is_accepted() {
    use stuffcloud_core::api_token::parse_timestamp;
    for text in NOT_A_TOKEN_EXPIRY {
        assert!(parse_timestamp(text).is_err(), "{text:?}");
    }
}

/// The rules of issuing a token (A-08): a token never widens itself, never creates a broader
/// token, never makes one that outlives it, and an admin-scoped token never lives without an
/// expiry.
#[test]
fn a_token_cannot_widen_itself_or_outlive_itself() {
    use stuffcloud_core::api_token::{DAY_MS, GrantLimits, GrantRefusal, Issuer, check_grant};
    use stuffcloud_core::policy::{Account, Subject, effective};
    use stuffcloud_core::scope::{Permission, Scopes};
    use stuffcloud_core::session::{Role, UserKind};
    const NOW: i64 = 1_800_000_000_000;
    let limits = GrantLimits {
        now: NOW,
        admin_max_ms: 90 * DAY_MS,
    };
    let owner = Account {
        login: "automation",
        kind: UserKind::Service,
        role: Role::Admin,
    };
    let scopes = Scopes::parse(["tokens:write", "admin:zones:read"]).unwrap();
    let has = effective(&Subject::Token {
        owner,
        scopes: &scopes,
    });
    let issuer = Issuer::Token {
        has: &has,
        expires_at: Some(NOW + DAY_MS),
    };
    let p = |text: &str| Permission::parse(text).unwrap();
    // Widening itself: its owner is an admin, the token is not.
    for wider in [
        &[p("admin:zones:write")][..],
        &[p("admin:tokens:write")],
        &[p("tokens:write"), p("sites:read")],
    ] {
        assert!(
            matches!(
                check_grant(&issuer, Role::Admin, wider, Some(NOW + DAY_MS), limits),
                Err(GrantRefusal::Wider(_))
            ),
            "{wider:?}"
        );
    }
    // Outliving itself, or an admin scope without an expiry.
    for expires_at in [None, Some(NOW + DAY_MS + 1), Some(NOW + 365 * DAY_MS)] {
        assert!(
            matches!(
                check_grant(
                    &issuer,
                    Role::Admin,
                    &[p("admin:zones:read")],
                    expires_at,
                    limits
                ),
                Err(GrantRefusal::Invalid(_))
            ),
            "{expires_at:?}"
        );
    }
    assert_eq!(
        check_grant(
            &issuer,
            Role::Admin,
            &[p("admin:zones:read"), p("tokens:read")],
            Some(NOW + DAY_MS),
            limits
        ),
        Ok(())
    );
}

/// #299: a token that makes tokens left its children alive after it was revoked or narrowed.
/// The rule the store applies to the children of a narrowed parent: a child that holds a scope
/// the parent lost, or that never expires under a parent that now does, no longer lies within it.
#[test]
fn a_child_does_not_keep_what_its_issuer_lost() {
    use stuffcloud_core::api_token::within_issuer;
    use stuffcloud_core::scope::Scopes;
    let wide = Scopes::parse(["tokens:write", "sites:write"]).unwrap();
    let narrow = Scopes::parse(["tokens:write"]).unwrap();
    let child = Scopes::parse(["sites:read"]).unwrap();
    // The child was made while the parent was wide and never expired.
    assert!(within_issuer(&wide, None, &child, None));
    // The parent loses `sites:write`: the child's `sites:read` is no longer granted by it.
    assert!(!within_issuer(&narrow, None, &child, None));
    // The parent now expires: a child that never does outlives it.
    assert!(!within_issuer(&wide, Some(1_800_000_000_000), &child, None));
    assert!(within_issuer(
        &wide,
        Some(1_800_000_000_000),
        &child,
        Some(1_800_000_000_000)
    ));
}

/// #317: a token rotated and changed tokens it did not make, its own parent among them, because
/// the only question asked was whether the target lies within the token. A parent with the same
/// scopes and expiry lies within its child just as the child lies within it, so "within" cannot
/// tell a descendant from an ancestor or a stranger: the store also asks whether the target
/// descends from the acting token (`crates/db/src/tokens.rs`, `in_subtree`; tested there and in
/// the `app` tests of the same name).
#[test]
fn lying_within_a_token_does_not_make_a_token_its_descendant() {
    use stuffcloud_core::api_token::within_issuer;
    use stuffcloud_core::scope::Scopes;
    let same = Scopes::parse(["tokens:write", "sites:read"]).unwrap();
    let narrower = Scopes::parse(["sites:read"]).unwrap();
    // Parent and child alike: each lies within the other.
    assert!(within_issuer(&same, None, &same, None));
    // A stranger narrower than the token lies within it too.
    assert!(within_issuer(&same, None, &narrower, None));
    // Only the other way round does "within" refuse.
    assert!(!within_issuer(&narrower, None, &same, None));
}

/// #320: a token with `admin:settings:write` pointed the `smtp` settings group at a server of
/// its own and received the reset mail of a person: a lasting session from a token. The writes
/// of the `smtp` and `signup` groups are declared `StepUp` (`crates/app/src/server.rs`, the
/// matrix test of `authz.rs`, ADR 0026): the scope passes `Permit`, never `StepUp`, whatever
/// the token holds, while a session that just proved the password passes both.
#[test]
fn a_token_never_passes_a_step_up_on_settings() {
    use stuffcloud_core::policy::{Account, Decision, Denial, Requirement, Subject, decide};
    use stuffcloud_core::scope::{Area, Level, Permission, Scopes};
    use stuffcloud_core::session::{Role, UserKind};
    let write = Permission::new(Area::AdminSettings, Level::Write);
    let admin = Account {
        login: "admin",
        kind: UserKind::Person,
        role: Role::Admin,
    };
    let scopes = Scopes::of(Permission::all());
    let token = Subject::Token {
        owner: admin,
        scopes: &scopes,
    };
    assert_eq!(decide(&token, Requirement::Permit(write)), Decision::Allow);
    assert_eq!(
        decide(&token, Requirement::StepUp(write)),
        Decision::Deny(Denial::SessionRequired)
    );
    assert_eq!(
        decide(&Subject::FreshSession(admin), Requirement::StepUp(write)),
        Decision::Allow
    );
    assert_eq!(
        decide(&Subject::Session(admin), Requirement::StepUp(write)),
        Decision::Deny(Denial::StepUpRequired)
    );
}

/// #320: the role was taken when a request was authenticated and the store checked only the
/// stored scopes of the acting token, so a role lowered meanwhile still granted an admin scope.
/// What a token may grant is its scopes within its owner's role now (`effective`); the store
/// reads the role with the token's row (`crates/db/src/tokens.rs`, `effective_scopes`, tested
/// there with a property test of the cascade a lower role starts).
#[test]
fn a_token_grants_nothing_beyond_its_owners_role_now() {
    use stuffcloud_core::api_token::within_issuer;
    use stuffcloud_core::policy::{Account, Subject, effective};
    use stuffcloud_core::scope::Scopes;
    use stuffcloud_core::session::{Role, UserKind};
    let stored = Scopes::parse(["admin:users:write", "tokens:write"]).unwrap();
    let child = Scopes::parse(["admin:users:read"]).unwrap();
    let may = |role: Role| {
        Scopes::of(effective(&Subject::Token {
            owner: Account {
                login: "robot",
                kind: UserKind::Service,
                role,
            },
            scopes: &stored,
        }))
    };
    // The stored scopes alone grant the child; under the owner's admin role too.
    assert!(within_issuer(&stored, None, &child, None));
    assert!(within_issuer(&may(Role::Admin), None, &child, None));
    // Once the owner is a moderator or a user, they do not.
    assert!(!within_issuer(&may(Role::Moderator), None, &child, None));
    assert!(!within_issuer(&may(Role::User), None, &child, None));
    // What the role still has is granted.
    let tokens = Scopes::parse(["tokens:read"]).unwrap();
    assert!(within_issuer(&may(Role::User), None, &tokens, None));
}

/// #300: the example secret of the API documentation has sixteen distinct digits, so it passed
/// for a random one, and an operator who copied it into the bootstrap file had an admin token
/// that everybody knows.
#[test]
fn the_documented_example_secret_does_not_look_random() {
    use stuffcloud_core::api_token::ApiSecret;
    // The first of the texts above is its digits without the prefix.
    let example = NOT_A_TOKEN_SECRET
        .iter()
        .find(|text| text.len() == 64)
        .map(|hex| format!("sct_{hex}"))
        .unwrap();
    let secret = ApiSecret::parse(example.as_bytes()).unwrap();
    assert!(!secret.looks_random());
}

/// #337: these passed for random ones: a row of number keys typed again and again, the hex digits
/// up and down, and the documented example with one digit changed.
#[test]
fn hand_typed_secrets_do_not_look_random() {
    use stuffcloud_core::api_token::ApiSecret;
    let keys: String = "1234567890".chars().cycle().take(64).collect();
    let up_and_down = "0123456789abcdeffedcba9876543210".repeat(2);
    let edited = ApiSecret::documented_example()
        .token()
        .to_hex()
        .replacen('9', "8", 1);
    for text in [keys, up_and_down, edited] {
        let secret = ApiSecret::parse(format!("sct_{text}").as_bytes()).unwrap();
        assert!(!secret.looks_random(), "{text}");
    }
}

/// #306: one stored scope of a newer release made every list of tokens fail after a rollback, so
/// nobody could find the token to revoke. It grants nothing, and the others keep working.
#[test]
fn a_stored_scope_of_a_newer_release_grants_nothing() {
    use stuffcloud_core::scope::{Permission, Scopes};
    for text in NOT_A_SCOPE {
        let (scopes, unknown) = Scopes::parse_stored(["sites:read", text, "tokens:read"]);
        assert!(unknown, "{text:?}");
        let granted: Vec<String> = Permission::all()
            .filter(|needed| scopes.covers(*needed))
            .map(|permission| permission.to_string())
            .collect();
        assert_eq!(granted, ["sites:read", "tokens:read"], "{text:?}");
    }
}

/// #305: a step-up is committed with the time of the clock, and the end of its window was
/// computed from the later of that time and the login. After the clock was set back the mark lay
/// before the login, the step-up counted for nothing and the answer was a 500 after the session
/// tokens had been changed. The mark alone decides now.
#[test]
fn a_step_up_after_the_clock_was_set_back_is_fresh() {
    use stuffcloud_core::second_factor::{STEP_UP_MS, fresh_until, step_up_expires_at};
    let login = 1_700_000_000_000;
    let now = login - 600_000;
    let until = step_up_expires_at(now);
    assert_eq!(until, now + STEP_UP_MS);
    assert_eq!(fresh_until(login, Some(now), now), Some(until));
    assert_eq!(fresh_until(login, Some(now), until - 1), Some(until));
    assert_eq!(fresh_until(login, Some(now), until), None);
    // The login itself, "in the future" now, still proves nothing.
    assert_eq!(fresh_until(login, None, now), None);
}

/// A-06: addresses that read as the provider's and lead somewhere else. The client secret and the keys
/// that sign a login depend on them (the same strings are seeds of the `oidc` fuzz target).
#[test]
fn addresses_that_lead_away_from_the_provider_stay_refused() {
    use stuffcloud_core::oidc::ProviderUrl;
    for text in [
        "https://id.example.com@example.net/",
        "https://id.example.com:x@example.net/",
        "https://example.net\\@id.example.com/",
        "https://example.net\\.id.example.com/",
        "https://id.example.com\t.example.net/",
        "https://id.example.com\r\nHost: example.net/",
        "https://id.example.com/..//example.net/",
        "https://id.example.com/%2e%2e/token",
        "https://id.example.com/token?next=https://example.net",
        "https://id.example.com/token#https://example.net",
        "https:id.example.com/",
        "https:/id.example.com/",
        "//id.example.com/",
        "javascript://id.example.com/%0aalert(1)",
        "http://localhost.example.net/",
        "http://127.0.0.1.example.net/",
        "http://0x7f000001/",
        "http://0.0.0.0/",
        "http://[::ffff:192.0.2.1]/",
        "https://id.ex\u{430}mple.com/",
    ] {
        assert!(ProviderUrl::parse(text).is_err(), "{text:?}");
    }
}

/// A-06: what somebody can put into the address the provider sends a browser back to. None of it reaches the
/// token endpoint or an account (the first ones are seeds of the `oidc` fuzz target).
#[test]
fn answers_that_carry_more_than_an_answer_stay_refused() {
    use stuffcloud_core::body::parse_action;
    use stuffcloud_core::oidc_login::{ProviderAccountRequest, ProviderAnswer};
    let state = "42".repeat(32);
    for body in [
        serde_json::json!({"state": state, "code": "a\ncode"}),
        serde_json::json!({"state": state, "code": "a\r\nAuthorization: x"}),
        serde_json::json!({"state": state, "code": "a\0"}),
        serde_json::json!({"state": state, "code": ["a", "b"]}),
        serde_json::json!({"state": state, "code": "a", "error": "access_denied"}),
        serde_json::json!({"state": state, "code": "a", "id_token": "e30.e30."}),
        serde_json::json!({"state": state.to_uppercase() + "0", "code": "a"}),
    ] {
        let text = body.to_string();
        assert!(
            parse_action::<ProviderAnswer>(text.as_bytes()).is_err(),
            "{text}"
        );
    }
    for login in ["\u{202e}root", "r\u{43e}ot", "root ", "root\0", "../root"] {
        let text = serde_json::json!({"ticket": state, "login": login}).to_string();
        assert!(parse_action::<ProviderAccountRequest>(text.as_bytes()).is_err());
    }
}

/// #493: names of a provider that looked like "anna", or like nothing, after they had been made harmless. The first
/// kind has to look different, the second to give way to the address.
#[test]
fn names_that_look_like_another_or_like_none_are_seen_through() {
    use stuffcloud_core::oidc::shown_name;
    for hidden in [
        '\u{ad}',
        '\u{34f}',
        '\u{61c}',
        '\u{115f}',
        '\u{1160}',
        '\u{17b4}',
        '\u{180b}',
        '\u{180e}',
        '\u{2065}',
        '\u{206a}',
        '\u{206f}',
        '\u{2800}',
        '\u{3164}',
        '\u{fe00}',
        '\u{fe0f}',
        '\u{ffa0}',
        '\u{fff9}',
        '\u{1d173}',
        '\u{e0001}',
        '\u{e0061}',
        '\u{e01ef}',
    ] {
        assert_eq!(
            shown_name(&format!("an{hidden}na")).as_deref(),
            Some("an\u{fffd}na"),
            "{hidden:?}"
        );
        for empty in [format!("{hidden}"), format!(" {hidden} {hidden}")] {
            assert_eq!(shown_name(&empty), None, "{hidden:?}");
        }
    }
}

/// #493: a name of a passkey or of the login button, or a text of the operator, that looks empty; emoji and
/// soft hyphens stay possible, and what was stored under the older rule is still read.
#[test]
fn texts_that_look_empty_stay_refused() {
    use stuffcloud_core::body::{Writable, parse_stored};
    use stuffcloud_core::legal::Legal;
    use stuffcloud_core::passkey::PasskeyName;
    use stuffcloud_core::smtp::valid_from_name;
    let legal = |imprint: &str| Legal {
        imprint: imprint.to_owned(),
        ..Legal::default()
    };
    for text in [
        "\u{3164}",
        "\u{2800}",
        "\u{ffa0}\u{ffa0}",
        "a\u{180e}b",
        "a\u{e0041}b",
    ] {
        assert!(PasskeyName::parse(text).is_err(), "{text:?}");
        assert!(!valid_from_name(text), "{text:?}");
        assert_eq!(legal(text).validate().len(), 1, "{text:?}");
        let stored = serde_json::to_string(&legal(text)).unwrap();
        assert_eq!(parse_stored::<Legal>(&stored), Some(legal(text)));
    }
    for text in ["\u{260e}\u{fe0f} desk", "Dienst\u{ad}konto"] {
        assert!(PasskeyName::parse(text).is_ok(), "{text:?}");
        assert!(valid_from_name(text), "{text:?}");
        assert_eq!(legal(text).validate(), [], "{text:?}");
    }
}

/// What somebody may try to reach another site through `edge` with (H-19, ADR 0060): hosts that another reader could take for
/// a known name, and forms in which another reader could find a second password.
#[test]
fn attacks_on_edge_are_rejected() {
    use stuffcloud_core::password_form::password_of;
    use stuffcloud_core::site_address::SiteAddress;
    for host in [
        "holiday.example.org.",
        "HOLIDAY.example.org",
        "holiday.example.org:443:80",
        "holiday.example.org:0443",
        "holiday.example.org@evil.example.net",
        "holiday.example.org/..",
        "holiday.example.org\\.evil.example.net",
        "holiday.example.org%2eevil",
        "holiday\u{3002}example.org",
        "holiday.example.org\0",
        "holiday.example.org, evil.example.net",
        "*.example.org",
        "192.0.2.1:",
    ] {
        assert_eq!(SiteAddress::parse(&[host.as_bytes()]), None, "{host:?}");
    }
    for body in [
        "password=a&password=b",
        "password[]=a",
        "PASSWORD=a",
        "password%3Da",
        "password=a\r\npassword=b&c",
    ] {
        assert_eq!(password_of(body.as_bytes()), None, "{body:?}");
    }
}

/// Bodies that took about a hundred times their length in memory as a tree of all their JSON (#532). None of them is built any more; what a
/// client gets for one stays the same.
#[test]
fn bodies_of_tiny_values_are_answered_as_before() {
    use stuffcloud_core::account::LoginRequest;
    use stuffcloud_core::body::{BodyError, MAX_VALUES, parse_action, parse_writable};
    use stuffcloud_core::field::FieldErrorCode;
    use stuffcloud_core::settings::ReservedNames;

    let codes = |error: BodyError| match error {
        BodyError::Invalid(errors) => errors
            .into_iter()
            .map(|error| (error.pointer.as_str().to_owned(), error.code))
            .collect::<Vec<_>>(),
        BodyError::Malformed(message) => panic!("{message}"),
    };
    let error = |pointer: &str, code| vec![(pointer.to_owned(), code)];
    for piece in [r#"{"":0}"#, "[0]", "[]", "0", r#""""#] {
        let many = vec![piece; MAX_VALUES + 1].join(",");
        let ignored = format!(r#"{{"names":["intranet"],"meta":[{many}]}}"#);
        assert!(parse_writable::<ReservedNames>(ignored.as_bytes()).is_ok());
        let read = format!(r#"{{"names":[{many}]}}"#);
        assert_eq!(
            codes(parse_writable::<ReservedNames>(read.as_bytes()).unwrap_err()),
            error("/names", FieldErrorCode::TooMany)
        );
        let unknown = format!(r#"{{"login":"a","password":"b","x":[{many}]}}"#);
        assert_eq!(
            codes(parse_action::<LoginRequest>(unknown.as_bytes()).unwrap_err()),
            error("/x", FieldErrorCode::UnknownField)
        );
    }
    // Nobody can say which of two passwords was meant.
    let twice = br#"{"login":"a","password":"b","password":"c"}"#;
    let Err(BodyError::Invalid(errors)) = parse_action::<LoginRequest>(twice) else {
        panic!("accepted");
    };
    assert_eq!(errors.len(), 1);
    assert_eq!(errors[0].detail, "duplicate field `password`");
}

/// The clock was two days ahead for five hours, and the seven days ended by it in between: from the second wrong look on, the look
/// before was wrong too, and the site stayed offline for two days after the clock was right again (#525, review of #568).
#[test]
fn an_end_between_two_wrong_looks_is_taken_back() {
    use stuffcloud_core::hosting_period::{HostingPeriod, Reading};
    use stuffcloud_core::site_state::GraceClock;

    const START: i64 = 1_800_000_000_000;
    const MINUTE: i64 = 60_000;
    const DAY: i64 = 1440 * MINUTE;
    let mut clock = GraceClock::default().read(START);
    let mut period = HostingPeriod::lose(
        None,
        Reading {
            now: START,
            shows: 0,
        },
    );
    let (ahead, right) = (4 * DAY + 21 * 60 * MINUTE, 5 * DAY + 2 * 60 * MINUTE);
    let mut was_over = false;
    for passed in (MINUTE..=8 * DAY).step_by(60_000) {
        let wrong = (ahead..right).contains(&passed);
        let now = START + passed + if wrong { 2 * DAY } else { 0 };
        let last = clock.read_at;
        clock = clock.read(now);
        period = period.look(
            Reading {
                now,
                shows: clock.shows,
            },
            last,
        );
        was_over |= wrong && period.is_over();
        if !wrong {
            assert_eq!(
                period.is_over(),
                passed >= 7 * DAY,
                "minute {}",
                passed / MINUTE
            );
        }
    }
    assert!(was_over);
}

/// The right came back while the clock was a year ahead: that year counted as used up, and as the time of the return. So the next
/// loss took the site offline at once, months later (#525, review of #568).
#[test]
fn a_return_under_a_clock_that_is_ahead_uses_nothing_up() {
    use stuffcloud_core::hosting_period::{HostingPeriod, Reading, STAYS_ONLINE_MS};

    const START: i64 = 1_800_000_000_000;
    const HOUR: i64 = 3_600_000;
    const DAY: i64 = 24 * HOUR;
    let at = |now: i64, shows: i64| Reading {
        now: START + now,
        shows,
    };
    let lost = HostingPeriod::lose(None, at(0, 0));
    let year = at(365 * DAY, HOUR);
    // Whether a look has seen the wrong clock before the return, or not.
    for lost in [lost, lost.look(year, Some(START))] {
        let back = lost.give_back(year).look(at(HOUR, HOUR), Some(year.now));
        let soon = HostingPeriod::lose(Some(back), at(2 * HOUR, 2 * HOUR));
        assert!(!soon.is_over());
        assert_eq!(soon.until(), Some(START + HOUR + STAYS_ONLINE_MS));
        let late = HostingPeriod::lose(Some(back), at(90 * DAY, 2 * HOUR));
        assert_eq!(late.until(), Some(START + 90 * DAY + STAYS_ONLINE_MS));
    }
}

/// A listed proxy named the client in `X-Real-IP` and passed on the `X-Forwarded-For` that the client had written, so everybody could be local
/// (review of #574). How Caddy lost the name of the client is in `tests/serving/test_serving.py` (`ProxyInFrontTest`).
#[test]
fn a_client_that_another_header_names_is_not_local() {
    use stuffcloud_core::client_ip::{
        LocalAddresses, forwarded_names_local_only, names_local_only,
    };

    let networks = LocalAddresses::default();
    for (value, local) in [
        ("203.0.113.9", false),
        ("192.168.1.9, 203.0.113.9", false),
        ("", false),
        ("192.168.1.9", true),
    ] {
        assert_eq!(
            names_local_only(value.as_bytes(), &networks),
            local,
            "{value}"
        );
    }
    assert!(!forwarded_names_local_only(
        b"for=\"192.168.1.9, for=203.0.113.9",
        &networks
    ));
}
