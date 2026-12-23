//! Property tests of the account administration (A-09): the query of the list and the rule of the
//! last admin.

use proptest::prelude::*;
use stuffcloud_core::admin_account::{
    AccountQuery, AccountState, AdminAccountSpec, MAX_AFTER_LEN, MAX_SEARCH_LEN,
    takes_the_last_admin,
};
use stuffcloud_core::list_query::MAX_PAGE;
use stuffcloud_core::query::MAX_QUERY_LEN;
use stuffcloud_core::session::Role;

fn escaped(text: &str) -> String {
    let bytes: Vec<String> = text.bytes().map(|byte| format!("%{byte:02x}")).collect();
    bytes.concat()
}

proptest! {
    /// Whatever a client sends, an accepted query is within the bounds.
    #[test]
    fn an_accepted_query_is_bounded(
        text in "(search|role|state|after|limit|x)?=?[a-zA-Z0-9%+&=_*. -]{0,40}",
    ) {
        if let Ok(query) = AccountQuery::parse(Some(&text)) {
            prop_assert!(text.len() <= MAX_QUERY_LEN);
            prop_assert!((1..=MAX_PAGE).contains(&query.limit));
            if let Some(search) = query.search {
                prop_assert!(!search.is_empty() && search.len() <= MAX_SEARCH_LEN);
                prop_assert!(!search.chars().any(|c| c.is_control() || c.is_ascii_uppercase()));
            }
            if let Some(after) = query.after {
                prop_assert!(after.len() <= MAX_AFTER_LEN);
            }
        }
    }

    /// Every query survives being written out with escapes and read again, in any order.
    #[test]
    fn a_query_reads_back(
        search in proptest::option::of("[a-z0-9%&=+_@. \u{e4}\u{df}]{1,30}"),
        role in proptest::option::of(proptest::sample::select(Role::ALL.to_vec())),
        state in proptest::option::of(proptest::sample::select(AccountState::ALL.to_vec())),
        after in proptest::option::of("[a-z0-9._&%-]{0,32}"),
        limit in 1..=MAX_PAGE,
        reversed in any::<bool>(),
    ) {
        let mut pairs = vec![format!("limit={limit}")];
        pairs.extend(search.as_ref().map(|text| format!("search={}", escaped(text))));
        pairs.extend(role.map(|role| format!("role={}", role.as_str())));
        pairs.extend(state.map(|state| format!("state={}", state.as_str())));
        pairs.extend(after.as_ref().map(|text| format!("after={}", escaped(text))));
        if reversed {
            pairs.reverse();
        }
        let expected = AccountQuery {
            search: search.map(|text| text.trim().to_owned()).filter(|text| !text.is_empty()),
            role,
            state,
            after,
            limit,
        };
        prop_assert_eq!(AccountQuery::parse(Some(&pairs.join("&"))), Ok(expected));
    }

    /// Any sequence of writes that the rule lets through leaves a usable admin, once there is one.
    #[test]
    fn the_rule_alone_keeps_an_admin(
        writes in proptest::collection::vec((0..4_usize, 0..3_usize, any::<bool>()), 0..40),
    ) {
        let mut accounts = [AdminAccountSpec { role: Role::User, state: AccountState::Active }; 4];
        accounts[0].role = Role::Admin;
        for (target, role, active) in writes {
            let next = AdminAccountSpec {
                role: Role::ALL[role],
                state: if active { AccountState::Active } else { AccountState::Disabled },
            };
            let another = accounts
                .iter()
                .enumerate()
                .any(|(index, spec)| index != target && spec.is_usable_admin(true));
            let before = accounts[target].is_usable_admin(true);
            if !takes_the_last_admin(before, next.is_usable_admin(true), another) {
                accounts[target] = next;
            }
            prop_assert!(accounts.iter().any(|spec| spec.is_usable_admin(true)));
        }
    }
}
