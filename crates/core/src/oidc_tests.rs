use serde_json::{Value, json};

use super::*;
use crate::body::{canonical, parse_writable_value};
use crate::secret::{Secret, SecretRef, binding_of, changed_binding};

const ISSUER: &str = "https://id.example.com/application/o/stuffcloud/";

fn sample() -> Oidc {
    Oidc {
        name: "Single sign-on".to_owned(),
        issuer: ISSUER.to_owned(),
        client_id: "stuffcloud".to_owned(),
        client_secret: Some(SecretField::Ref(SecretRef {
            name: "STUFFCLOUD_SECRET_OIDC".to_owned(),
        })),
        scopes: vec!["profile".to_owned(), "email".to_owned()],
        provisioning: Provisioning::Create,
        groups_claim: Some("groups".to_owned()),
        roles: vec![
            mapped("stuffcloud-admins", Role::Admin),
            mapped("stuffcloud-moderators", Role::Moderator),
        ],
    }
}

fn mapped(group: &str, role: Role) -> GroupRole {
    GroupRole {
        group: group.to_owned(),
        role,
    }
}

fn problems(oidc: &Oidc) -> Vec<(String, FieldErrorCode, String)> {
    oidc.validate()
        .into_iter()
        .map(|e| (e.pointer.as_str().to_owned(), e.code, e.detail))
        .collect()
}

fn only(oidc: &Oidc) -> (String, FieldErrorCode, String) {
    let mut found = problems(oidc);
    assert_eq!(found.len(), 1, "{found:?}");
    found.remove(0)
}

fn invalid(pointer: &str, detail: &str) -> (String, FieldErrorCode, String) {
    (
        pointer.to_owned(),
        FieldErrorCode::InvalidValue,
        detail.to_owned(),
    )
}

#[test]
fn the_sample_is_valid_and_so_is_a_public_client_without_roles() {
    assert_eq!(problems(&sample()), []);
    let public = Oidc {
        client_secret: None,
        scopes: Vec::new(),
        provisioning: Provisioning::LinkedOnly,
        groups_claim: None,
        roles: Vec::new(),
        ..sample()
    };
    assert_eq!(problems(&public), []);
}

#[test]
fn the_document_has_every_field_and_reads_back() {
    let document = json!({
        "name": "Single sign-on",
        "issuer": ISSUER,
        "client_id": "stuffcloud",
        "client_secret": {"ref": "STUFFCLOUD_SECRET_OIDC"},
        "scopes": ["profile", "email"],
        "provisioning": "create",
        "groups_claim": "groups",
        "roles": [
            {"group": "stuffcloud-admins", "role": "admin"},
            {"group": "stuffcloud-moderators", "role": "moderator"}
        ]
    });
    let read: Oidc = parse_writable_value(document.clone()).unwrap();
    assert_eq!(read, sample());
    let written: Value = serde_json::from_str(&canonical(&read)).unwrap();
    assert_eq!(written, document);
    assert_eq!(
        Oidc::FIELDS.len(),
        document.as_object().map_or(0, serde_json::Map::len)
    );
    assert_eq!(
        serde_json::to_value(Provisioning::LinkedOnly).unwrap(),
        json!("linked-only")
    );
}

#[test]
fn addresses_of_a_provider() {
    for good in [
        ISSUER,
        "https://id.example.com",
        "https://id.example.com/",
        "https://id.example.com:8443/realms/home_1~a",
        "https://192.0.2.7/a",
        "https://[2001:db8::7]/a",
        "http://localhost:9000/a/",
        "http://id.localhost/a",
        "http://127.0.0.1:9000",
        "http://[::1]:9000",
    ] {
        assert_eq!(ProviderUrl::parse(good).unwrap().as_str(), good);
    }
    for (bad, error) in [
        ("", ProviderUrlError::Length),
        ("id.example.com", ProviderUrlError::Address),
        ("ftp://id.example.com", ProviderUrlError::Address),
        ("https://", ProviderUrlError::Address),
        ("https:///a", ProviderUrlError::Address),
        ("https://ID.example.com/", ProviderUrlError::Address),
        ("HTTPS://id.example.com/", ProviderUrlError::Address),
        ("https://id.example.com:443/", ProviderUrlError::Address),
        ("https://me@id.example.com/", ProviderUrlError::Address),
        ("https://id.example.com?a", ProviderUrlError::Address),
        ("http://id.example.com/", ProviderUrlError::NotSecure),
        ("http://192.0.2.7/", ProviderUrlError::NotSecure),
        ("http://notlocalhost/", ProviderUrlError::NotSecure),
        ("https://id.example.com//a", ProviderUrlError::Path),
        ("https://id.example.com/a//", ProviderUrlError::Path),
        ("https://id.example.com/../a", ProviderUrlError::Path),
        ("https://id.example.com/a/.", ProviderUrlError::Path),
        ("https://id.example.com/a/..", ProviderUrlError::Path),
        ("https://id.example.com/a?b=c", ProviderUrlError::Path),
        ("https://id.example.com/a#b", ProviderUrlError::Path),
        ("https://id.example.com/%2e", ProviderUrlError::Path),
        ("https://id.example.com/a b", ProviderUrlError::Path),
        ("https://id.example.com/a\r\nb", ProviderUrlError::Path),
        ("https://id.example.com/\u{e4}", ProviderUrlError::Path),
    ] {
        assert_eq!(ProviderUrl::parse(bad), Err(error), "{bad:?}");
    }
    let base = "https://id.example.com/";
    let fits = format!("{base}{}", "a".repeat(MAX_URL_LEN - base.len()));
    assert!(ProviderUrl::parse(&fits).is_ok());
    assert_eq!(
        ProviderUrl::parse(&format!("{fits}a")),
        Err(ProviderUrlError::Length)
    );
}

#[test]
fn an_address_has_an_origin_and_a_discovery_document() {
    let issuer = sample().issuer_url().unwrap();
    assert_eq!(issuer.origin().to_string(), "https://id.example.com");
    for (issuer, discovery) in [
        (
            ISSUER,
            "https://id.example.com/application/o/stuffcloud/.well-known/openid-configuration",
        ),
        (
            "https://id.example.com",
            "https://id.example.com/.well-known/openid-configuration",
        ),
    ] {
        assert_eq!(ProviderUrl::parse(issuer).unwrap().discovery(), discovery);
    }
}

#[test]
fn the_redirect_uri_comes_from_the_app_address() {
    let app = Origin::parse(b"https://app.example.com:8443").unwrap();
    assert_eq!(
        redirect_uri(&app),
        "https://app.example.com:8443/login/oidc"
    );
}

#[test]
fn messages_of_addresses() {
    for (error, text) in [
        (
            ProviderUrlError::Length,
            "the address must have 1 to 512 characters",
        ),
        (
            ProviderUrlError::Address,
            "the address must be https:// and a host in lowercase, without user information and without the default port",
        ),
        (
            ProviderUrlError::NotSecure,
            "the address must start with https:// (http:// works only on localhost)",
        ),
        (
            ProviderUrlError::Path,
            "the path of the address has letters, digits, '-', '.', '_' and '~' between single slashes, and no query or fragment",
        ),
    ] {
        assert_eq!(error.to_string(), text);
    }
}

#[test]
fn the_client_is_checked() {
    let named = |name: &str| Oidc {
        name: name.to_owned(),
        ..sample()
    };
    let text = "the name must have 1 to 64 characters, no control character, no '<', '>', '\"' or '\\' and no space at either end";
    for bad in ["", " a", "a\nb", "<b>"] {
        assert_eq!(only(&named(bad)), invalid("/name", text), "{bad:?}");
    }
    let issuer = Oidc {
        issuer: "http://id.example.com/".to_owned(),
        ..sample()
    };
    assert_eq!(
        only(&issuer),
        invalid("/issuer", &ProviderUrlError::NotSecure.to_string())
    );
    let client = |id: &str| Oidc {
        client_id: id.to_owned(),
        ..sample()
    };
    let text = "the client id must have 1 to 256 visible ASCII characters";
    for bad in ["", "a b", "a\n", "\u{e4}", &"a".repeat(257)] {
        assert_eq!(only(&client(bad)), invalid("/client_id", text), "{bad:?}");
    }
    assert_eq!(problems(&client(&"a".repeat(256))), []);
    let secret = Oidc {
        client_secret: Some(SecretField::Ref(SecretRef {
            name: "PATH".to_owned(),
        })),
        ..sample()
    };
    assert_eq!(
        only(&secret),
        invalid(
            "/client_secret/ref",
            "a secret reference must start with STUFFCLOUD_SECRET_"
        )
    );
}

#[test]
fn scopes_are_checked() {
    let with = |scopes: &[&str]| Oidc {
        scopes: scopes.iter().map(|scope| (*scope).to_owned()).collect(),
        ..sample()
    };
    assert_eq!(
        only(&with(&["openid"])),
        invalid("/scopes/0", "openid is always asked for and is not listed")
    );
    let text = "a scope has 1 to 128 visible ASCII characters other than '\"' and '\\'";
    for bad in ["", "a b", "a\"", "a\\", &"a".repeat(129)] {
        assert_eq!(only(&with(&["email", bad])), invalid("/scopes/1", text));
    }
    assert_eq!(problems(&with(&[&"a".repeat(128)])), []);
    assert_eq!(
        only(&with(&["email", "profile", "email"])),
        (
            "/scopes/2".to_owned(),
            FieldErrorCode::Duplicate,
            "\"email\" is already listed at /scopes/0".to_owned()
        )
    );
    let many: Vec<String> = (0..=MAX_SCOPES).map(|n| format!("s{n}")).collect();
    let many: Vec<&str> = many.iter().map(String::as_str).collect();
    assert_eq!(problems(&with(&many[..MAX_SCOPES])), []);
    assert_eq!(
        only(&with(&many)),
        (
            "/scopes".to_owned(),
            FieldErrorCode::TooMany,
            "17 entries given, at most 16 are allowed".to_owned()
        )
    );
}

#[test]
fn a_claim_and_its_groups_come_together() {
    let without_roles = Oidc {
        roles: Vec::new(),
        ..sample()
    };
    assert_eq!(
        only(&without_roles),
        (
            "/roles".to_owned(),
            FieldErrorCode::MissingField,
            "a groups claim needs at least one group with a role".to_owned()
        )
    );
    let without_claim = Oidc {
        groups_claim: None,
        ..sample()
    };
    assert_eq!(
        only(&without_claim),
        (
            "/groups_claim".to_owned(),
            FieldErrorCode::MissingField,
            "groups with a role need the claim that lists the groups".to_owned()
        )
    );
    let claim = |claim: &str| Oidc {
        groups_claim: Some(claim.to_owned()),
        ..sample()
    };
    let text = "the name of the claim must have 1 to 128 visible ASCII characters";
    for bad in ["", "a b", &"a".repeat(129)] {
        assert_eq!(only(&claim(bad)), invalid("/groups_claim", text));
    }
    for good in ["https://example.com/groups", &"a".repeat(128)] {
        assert_eq!(problems(&claim(good)), []);
    }
}

#[test]
fn groups_are_checked() {
    let with = |groups: &[&str]| Oidc {
        roles: groups
            .iter()
            .map(|group| mapped(group, Role::User))
            .collect(),
        ..sample()
    };
    let text = "a group has 1 to 256 bytes and no control or invisible character";
    for bad in ["", "a\n", "a\u{200b}", &"a".repeat(257)] {
        assert_eq!(only(&with(&["a", bad])), invalid("/roles/1", text));
    }
    assert_eq!(problems(&with(&["M\u{fc}ller & co", &"a".repeat(256)])), []);
    assert_eq!(
        only(&with(&["a", "a"])),
        (
            "/roles/1".to_owned(),
            FieldErrorCode::Duplicate,
            "\"a\" is already listed at /roles/0".to_owned()
        )
    );
    let many: Vec<String> = (0..=MAX_ROLES).map(|n| format!("g{n}")).collect();
    let many: Vec<&str> = many.iter().map(String::as_str).collect();
    assert_eq!(problems(&with(&many[..MAX_ROLES])), []);
    assert_eq!(only(&with(&many)).1, FieldErrorCode::TooMany);
}

#[test]
fn the_highest_group_gives_the_role() {
    let role = |oidc: &Oidc, groups: &[&str]| {
        let groups: Vec<String> = groups.iter().map(|group| (*group).to_owned()).collect();
        oidc.role_of(&groups)
    };
    let oidc = sample();
    assert_eq!(role(&oidc, &[]), Some(Role::User));
    assert_eq!(role(&oidc, &["others"]), Some(Role::User));
    assert_eq!(role(&oidc, &["Stuffcloud-Admins"]), Some(Role::User));
    assert_eq!(
        role(&oidc, &["stuffcloud-moderators"]),
        Some(Role::Moderator)
    );
    for both in [
        ["stuffcloud-moderators", "stuffcloud-admins"],
        ["stuffcloud-admins", "stuffcloud-moderators"],
    ] {
        assert_eq!(role(&oidc, &both), Some(Role::Admin));
    }
    let unmanaged = Oidc {
        roles: Vec::new(),
        ..sample()
    };
    assert_eq!(role(&unmanaged, &["stuffcloud-admins"]), None);
}

#[test]
fn the_secret_is_bound_to_the_issuer() {
    let [slot] = Oidc::SECRETS else {
        panic!("one secret field");
    };
    assert_eq!(slot.field, "client_secret");
    let mut oidc = sample();
    assert!((slot.get)(&oidc).is_some());
    let binding = binding_of("settings", Oidc::GROUP, "client_secret");
    assert_eq!(binding, ["issuer"]);
    assert_eq!(binding_of("settings", Oidc::GROUP, "client_id"), [""; 0]);
    let before = canonical(&oidc);
    oidc.client_id = "other".to_owned();
    assert_eq!(
        changed_binding(&before, &canonical(&oidc), binding),
        [""; 0]
    );
    oidc.issuer = "https://id.example.net/".to_owned();
    assert_eq!(
        changed_binding(&before, &canonical(&oidc), binding),
        ["issuer"]
    );
    oidc.client_secret = Some(SecretField::Value(Secret::new("canary".to_owned())));
    assert!(!canonical(&oidc).contains("canary"));
    assert!(!format!("{oidc:?}").contains("canary"));
    oidc.client_secret = None;
    assert!((slot.get)(&oidc).is_none());
}

#[test]
fn a_name_of_the_provider_is_shown_harmless() {
    let full = "\u{e4}".repeat(MAX_SHOWN_NAME_CHARS);
    for (name, shown) in [
        ("anna", Some("anna")),
        (" Anna B. ", Some("Anna B.")),
        ("", None),
        (" \n\t ", None),
        ("a\nb\0c", Some("a\u{fffd}b\u{fffd}c")),
        ("a\u{202e}b", Some("a\u{fffd}b")),
        ("a\u{61c}b\u{200b}", Some("a\u{fffd}b\u{fffd}")),
        ("anna\u{ad}", Some("anna\u{fffd}")),
        ("an\u{fe0f}na", Some("an\u{fffd}na")),
        ("\u{3164}", None),
        ("\u{2800} \u{200b}", None),
        ("\u{fffd}", None),
        ("\u{3164}a", Some("\u{fffd}a")),
        (full.as_str(), Some(full.as_str())),
    ] {
        assert_eq!(shown_name(name).as_deref(), shown, "{name:?}");
    }
    assert_eq!(
        shown_name(&format!("{full}b")),
        Some(format!("{full}\u{2026}"))
    );
    // What is cut off does not count: nothing of it is shown.
    let empty = "\u{3164}".repeat(MAX_SHOWN_NAME_CHARS);
    assert_eq!(shown_name(&format!("{empty}b")), None);
    assert_eq!(MAX_SHOWN_NAME_CHARS, 64);
}

#[test]
fn login_names_are_proposed() {
    for (name, login) in [
        ("anna", Some("anna")),
        ("Anna.B", Some("anna.b")),
        ("anna@example.com", Some("anna")),
        ("", None),
        ("al", None),
        ("@example.com", None),
        ("anna b", None),
        ("\u{e4}nna", None),
    ] {
        let proposed = login_name(name);
        assert_eq!(proposed.as_ref().map(Login::as_str), login, "{name:?}");
    }
}
