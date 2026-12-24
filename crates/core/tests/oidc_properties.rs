//! Property tests of the `oidc` settings group (A-06): addresses of a provider, roles from groups and
//! proposed login names.

use proptest::prelude::*;
use stuffcloud_core::csrf::Scheme;
use stuffcloud_core::oidc::{GroupRole, Oidc, ProviderUrl, Provisioning, login_name};
use stuffcloud_core::session::Role;

fn role() -> impl Strategy<Value = Role> {
    prop_oneof![Just(Role::User), Just(Role::Moderator), Just(Role::Admin)]
}

fn with_roles(roles: Vec<(String, Role)>) -> Oidc {
    Oidc {
        name: "Single sign-on".to_owned(),
        issuer: "https://id.example.com/".to_owned(),
        client_id: "stuffcloud".to_owned(),
        client_secret: None,
        scopes: Vec::new(),
        provisioning: Provisioning::Create,
        groups_claim: Some("groups".to_owned()),
        roles: roles
            .into_iter()
            .map(|(group, role)| GroupRole { group, role })
            .collect(),
    }
}

proptest! {
    /// What is accepted is kept letter by letter, and has nothing that leads elsewhere.
    #[test]
    fn an_accepted_address_is_plain(
        text in "(https?|HTTPS|ftp)://[a-zA-Z0-9.@\\[\\]:-]{0,20}(/[a-z.%?#\\\\ ]{0,5}){0,4}"
    ) {
        if let Ok(url) = ProviderUrl::parse(&text) {
            prop_assert_eq!(url.as_str(), text.as_str());
            let origin = url.origin().to_string();
            prop_assert!(text.starts_with(&origin));
            prop_assert!(!text.contains(['@', '?', '#', '%', '\\', ' ']));
            prop_assert!(!text.contains("/../") && !text.ends_with("/.."));
            let host = url.origin().host();
            let here = host.ends_with("localhost") || host.starts_with("127.") || host == "[::1]";
            prop_assert!(here || url.origin().scheme() == Scheme::Https);
            prop_assert!(url.discovery().starts_with(&origin));
            prop_assert!(!url.discovery().contains("//.well-known"));
        }
    }

    #[test]
    fn plain_addresses_are_accepted(
        host in "[a-z]([a-z0-9]{0,8}[a-z0-9])?\\.example\\.com",
        path in "(/[A-Za-z0-9_~-]{1,8}){0,4}/?"
    ) {
        let address = format!("https://{host}{path}");
        prop_assert!(ProviderUrl::parse(&address).is_ok());
    }

    /// More groups never give less, and the order says nothing.
    #[test]
    fn a_role_grows_with_the_groups(
        roles in prop::collection::vec(("[a-d]", role()), 1..6),
        mut groups in prop::collection::vec("[a-f]", 0..6),
        more in "[a-f]",
    ) {
        let oidc = with_roles(roles.clone());
        let before = oidc.role_of(&groups);
        let mapped = groups.iter().any(|group| roles.iter().any(|(name, _)| name == group));
        prop_assert!(before.is_some());
        prop_assert!(mapped || before == Some(Role::User));
        groups.reverse();
        prop_assert_eq!(oidc.role_of(&groups), before);
        groups.push(more);
        prop_assert!(oidc.role_of(&groups) >= before);
    }

    #[test]
    fn without_a_mapping_the_provider_gives_no_role(
        groups in prop::collection::vec(any::<String>(), 0..5)
    ) {
        prop_assert_eq!(with_roles(Vec::new()).role_of(&groups), None);
    }

    /// A proposal is the lowercase form of what stands before the `@`, or there is none.
    #[test]
    fn a_proposed_name_is_the_name(name in "[A-Za-z0-9._@ -]{0,40}") {
        if let Some(login) = login_name(&name) {
            let lower = name.to_ascii_lowercase();
            prop_assert_eq!(Some(login.as_str()), lower.split('@').next());
        }
    }
}
