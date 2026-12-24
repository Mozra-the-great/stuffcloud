//! Property tests of the `oidc` settings group (A-06): addresses of a provider, roles from groups and
//! proposed login names.

use proptest::prelude::*;
use stuffcloud_core::account::Login;
use stuffcloud_core::body::parse_action;
use stuffcloud_core::csrf::Scheme;
use stuffcloud_core::oidc::{
    GroupRole, MAX_SHOWN_NAME_CHARS, Oidc, ProviderUrl, Provisioning, login_name, shown_name,
};
use stuffcloud_core::oidc_login::{MAX_CODE_LEN, ProviderAccountRequest, ProviderAnswer};
use stuffcloud_core::session::Role;
use stuffcloud_core::smtp::is_unsafe_char;
use stuffcloud_core::token::Token;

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

    /// Whatever the provider calls somebody: what is shown is short, has nothing invisible, and is the beginning
    /// of it.
    #[test]
    fn a_shown_name_is_bounded_and_visible(name in "\\PC{0,80}|[a-z\u{0}-\u{20}\u{61c}\u{200b}-\u{202e}\u{2066}-\u{2069}]{0,80}") {
        let Some(shown) = shown_name(&name) else {
            prop_assert!(name.trim().is_empty());
            return Ok(());
        };
        prop_assert!((1..=MAX_SHOWN_NAME_CHARS + 1).contains(&shown.chars().count()));
        let invisible = |c| is_unsafe_char(c) || c == '\u{61c}';
        prop_assert!(!shown.chars().any(invisible));
        for (is, was) in shown.chars().take(MAX_SHOWN_NAME_CHARS).zip(name.trim().chars()) {
            prop_assert!(is == was || is == char::REPLACEMENT_CHARACTER);
        }
    }

    /// What a browser brings back from a provider is bounded and printable, or refused.
    #[test]
    fn an_accepted_answer_can_be_sent_on(
        state in "[0-9a-f]{64}|[0-9a-fA-F ]{60,66}",
        code in "[ -~]{0,20}|\\PC{0,8}",
        iss in prop::option::of("[ -~]{0,20}|\\PC{0,8}"),
    ) {
        let body = serde_json::json!({"state": state, "code": code, "iss": iss}).to_string();
        let printable = |text: &str| !text.is_empty() && text.bytes().all(|byte| (0x20..0x7f).contains(&byte));
        let right = Token::parse(state.as_bytes()).is_ok()
            && printable(&code)
            && iss.as_deref().is_none_or(printable);
        match parse_action::<ProviderAnswer>(body.as_bytes()) {
            Ok(answer) => {
                prop_assert!(right);
                prop_assert_eq!((answer.state, answer.code, answer.iss), (state, code, iss));
            }
            Err(_refused) => prop_assert!(!right),
        }
    }

    #[test]
    fn a_long_code_is_refused(length in MAX_CODE_LEN.saturating_sub(2)..MAX_CODE_LEN.saturating_add(3)) {
        let code = "c".repeat(length);
        let body = serde_json::json!({"state": "0".repeat(64), "code": code}).to_string();
        prop_assert_eq!(parse_action::<ProviderAnswer>(body.as_bytes()).is_ok(), length <= MAX_CODE_LEN);
    }

    #[test]
    fn a_chosen_name_is_a_login_name(login in "[a-z0-9._-]{0,34}|\\PC{0,8}") {
        let body = serde_json::json!({"ticket": "0".repeat(64), "login": login}).to_string();
        let read = parse_action::<ProviderAccountRequest>(body.as_bytes());
        prop_assert_eq!(read.is_ok(), Login::parse(&login).is_ok());
    }
}
