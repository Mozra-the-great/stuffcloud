//! Property tests of the API token building blocks (A-08): the secret format and its visible
//! prefix, token names, timestamps, the writable shape and the rules of issuing a token.

use std::collections::BTreeSet;

use proptest::prelude::*;
use stuffcloud_core::api_token::{
    ApiSecret, DAY_MS, GrantLimits, GrantRefusal, Issuer, MAX_TIMESTAMP_MS, SECRET_PREFIX,
    TokenName, TokenSpec, VISIBLE_LEN, check_grant, format_timestamp, is_visible_prefix,
    parse_timestamp, secret_from, within_issuer,
};
use stuffcloud_core::body::Writable;
use stuffcloud_core::policy::{Account, Subject, effective, role_permissions};
use stuffcloud_core::scope::{Permission, Scopes, beyond};
use stuffcloud_core::session::{Role, UserKind};

fn role() -> impl Strategy<Value = Role> {
    prop::sample::select(Role::ALL.to_vec())
}

fn permission() -> impl Strategy<Value = Permission> {
    prop::sample::select(Permission::all().collect::<Vec<_>>())
}

fn permissions() -> impl Strategy<Value = Vec<Permission>> {
    prop::collection::vec(permission(), 0..8)
}

fn person(role: Role) -> Account<'static> {
    Account {
        login: "someone",
        kind: UserKind::Person,
        role,
    }
}

const NOW: i64 = 1_800_000_000_000;

proptest! {
    #[test]
    fn a_secret_prints_and_parses_back(bytes in any::<[u8; 32]>()) {
        let secret = secret_from(bytes);
        let text = secret.expose();
        prop_assert!(text.starts_with(SECRET_PREFIX));
        prop_assert_eq!(text.len(), 68);
        prop_assert!(text.bytes().skip(4).all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte)));
        prop_assert_eq!(ApiSecret::parse(text.as_bytes()), Ok(secret.clone()));
        let prefix = secret.visible_prefix();
        prop_assert_eq!(prefix.len(), VISIBLE_LEN);
        prop_assert!(is_visible_prefix(&prefix));
        prop_assert!(text.starts_with(&prefix));
        let debug = format!("{secret:?}");
        prop_assert!(!debug.contains(text.strip_prefix(SECRET_PREFIX).unwrap()));
    }

    #[test]
    fn a_secret_text_is_accepted_only_in_its_one_form(text in "\\PC{0,80}") {
        if let Ok(secret) = ApiSecret::parse(text.as_bytes()) {
            prop_assert_eq!(secret.expose(), text);
        }
    }

    #[test]
    fn a_changed_secret_is_another_or_none(bytes in any::<[u8; 32]>(), index in 0_usize..68, byte in any::<u8>()) {
        let text = secret_from(bytes).expose();
        let mut changed = text.clone().into_bytes();
        changed[index] = byte;
        match ApiSecret::parse(&changed) {
            Ok(other) => {
                prop_assert_eq!(other.expose().into_bytes(), changed.clone());
                prop_assert_eq!(changed == text.into_bytes(), other == secret_from(bytes));
            }
            Err(_error) => prop_assert_ne!(changed, text.into_bytes()),
        }
    }

    #[test]
    fn names_are_kept_exactly(text in "[a-z0-9._\\-A-Z/ ]{0,70}") {
        match TokenName::parse(&text) {
            Ok(name) => {
                prop_assert_eq!(name.as_str(), text.as_str());
                prop_assert!(!text.is_empty() && text.len() <= 64);
                prop_assert!(text.bytes().next().is_some_and(|byte| byte.is_ascii_alphanumeric()));
            }
            Err(_error) => prop_assert!(
                text.is_empty()
                    || text.len() > 64
                    || text.bytes().any(|byte| !(byte.is_ascii_lowercase() || byte.is_ascii_digit() || b"._-".contains(&byte)))
                    || text.starts_with(['.', '_', '-'])
            ),
        }
    }

    #[test]
    fn timestamps_round_trip(seconds in 0_i64..=MAX_TIMESTAMP_MS / 1000) {
        let millis = seconds.saturating_mul(1000);
        let text = format_timestamp(millis).unwrap();
        prop_assert_eq!(text.len(), 20);
        prop_assert_eq!(parse_timestamp(&text), Ok(millis));
        // A fraction of a second is dropped, never rounded up.
        prop_assert_eq!(format_timestamp(millis.saturating_add(999)), Some(text));
    }

    #[test]
    fn a_parsed_timestamp_formats_back_to_its_text(text in "[0-9]{4}-[0-9]{2}-[0-9]{2}T[0-9]{2}:[0-9]{2}:[0-9]{2}Z") {
        if let Ok(millis) = parse_timestamp(&text) {
            prop_assert_eq!(format_timestamp(millis), Some(text));
        }
    }

    #[test]
    fn the_stored_form_of_a_valid_spec_is_valid_and_stable(scopes in permissions(), expiry in prop::option::of(0_i64..=MAX_TIMESTAMP_MS / 1000)) {
        let set = Scopes::of(scopes.clone());
        let stored = TokenSpec::of(&set, expiry.map(|seconds| seconds.saturating_mul(1000)));
        prop_assert!(stored.validate().is_empty());
        prop_assert_eq!(stored.scope_set(), set.clone());
        prop_assert_eq!(stored.expiry(), expiry.map(|seconds| seconds.saturating_mul(1000)));
        prop_assert_eq!(TokenSpec::of(&stored.scope_set(), stored.expiry()), stored);
    }

    /// The subset rule: whatever a token asks for, what it is allowed to grant is within what it
    /// has itself, and a token can always grant itself again.
    #[test]
    fn a_token_never_grants_more_than_it_has(
        owner in role(),
        own in permissions(),
        requested in permissions(),
        target in role(),
    ) {
        let scopes = Scopes::of(own);
        let has = effective(&Subject::Token { owner: person(owner), scopes: &scopes });
        let issuer = Issuer::Token { has: &has, expires_at: Some(NOW + DAY_MS) };
        let limits = GrantLimits { now: NOW, admin_max_ms: 90 * DAY_MS };
        let result = check_grant(&issuer, target, &requested, Some(NOW + DAY_MS), limits);
        let wanted: BTreeSet<Permission> = requested.iter().copied().collect();
        match &result {
            Ok(()) => {
                prop_assert!(wanted.is_subset(&has));
                prop_assert!(wanted.is_subset(&role_permissions(target)));
            }
            Err(GrantRefusal::Wider(missing)) => {
                prop_assert!(!missing.is_empty());
                for scope in missing {
                    prop_assert!(!has.contains(scope));
                    prop_assert!(wanted.contains(scope));
                }
            }
            Err(GrantRefusal::Invalid(errors)) => {
                prop_assert!(wanted.is_subset(&has));
                prop_assert!(!errors.is_empty());
                prop_assert!(!wanted.is_subset(&role_permissions(target)));
            }
        }
        // Exactly the scopes it has (within its owner's role) it may always hand on to a token
        // of the same owner that ends with it.
        let itself: Vec<Permission> = has.iter().copied().collect();
        prop_assert_eq!(check_grant(&issuer, owner, &itself, Some(NOW + DAY_MS), limits), Ok(()));
    }

    /// A refusal for scopes comes before every field rule, and admin scopes are never granted
    /// without an expiry.
    #[test]
    fn admin_scopes_always_expire(owner in role(), requested in permissions(), forever in any::<bool>()) {
        let has = role_permissions(owner);
        let issuer = Issuer::Session { has: &has };
        let limits = GrantLimits { now: NOW, admin_max_ms: 90 * DAY_MS };
        let expires_at = if forever { None } else { Some(NOW + DAY_MS) };
        if check_grant(&issuer, owner, &requested, expires_at, limits).is_ok() && forever {
            prop_assert!(requested.iter().all(|scope| !scope.area.is_admin()));
        }
    }

    /// The rule that ties a child to its issuer, written out: every scope of the child is
    /// covered by the parent's and the child does not outlive the parent.
    #[test]
    fn a_child_is_within_its_issuer_by_scopes_and_expiry(
        parent in permissions(),
        child in permissions(),
        parent_expiry in prop::option::of(0_i64..1000),
        child_expiry in prop::option::of(0_i64..1000),
    ) {
        let parent = Scopes::of(parent);
        let child = Scopes::of(child);
        let scopes_within = child.iter().all(|scope| parent.covers(scope));
        let expiry_within = match (parent_expiry, child_expiry) {
            (None, _) => true,
            (Some(_), None) => false,
            (Some(parent_at), Some(child_at)) => child_at <= parent_at,
        };
        prop_assert_eq!(
            within_issuer(&parent, parent_expiry, &child, child_expiry),
            scopes_within && expiry_within
        );
        // Reflexive: a token is within itself.
        prop_assert!(within_issuer(&parent, parent_expiry, &parent, parent_expiry));
    }

    /// The subset rule by what the scopes really allow: something lies beyond exactly when the
    /// child could do more than the parent. What is named is asked for and not held.
    #[test]
    fn beyond_names_what_the_parent_cannot_do(parent in permissions(), child in permissions()) {
        let parent = Scopes::of(parent);
        let child = Scopes::of(child);
        let can = |scopes: &Scopes| -> BTreeSet<Permission> {
            Permission::all().filter(|needed| scopes.covers(*needed)).collect()
        };
        let missing = beyond(parent.as_set(), child.iter());
        prop_assert_eq!(missing.is_empty(), can(&child).is_subset(&can(&parent)));
        for scope in &missing {
            prop_assert!(child.as_set().contains(scope));
            prop_assert!(!parent.covers(*scope));
        }
        prop_assert!(beyond(parent.as_set(), parent.iter()).is_empty());
    }

    /// The check of a grant and the check of a child are one rule: for the same scopes and an
    /// expiry both accept, a token may issue exactly what lies within it.
    #[test]
    fn a_grant_and_a_child_are_judged_alike(own in permissions(), requested in permissions()) {
        let scopes = Scopes::of(own);
        let at = Some(NOW + DAY_MS);
        let limits = GrantLimits { now: NOW, admin_max_ms: 90 * DAY_MS };
        // `has` as the token stores it: a `write` brings its `read` here too.
        let issuer = Issuer::Token { has: scopes.as_set(), expires_at: at };
        prop_assert_eq!(
            check_grant(&issuer, Role::Admin, &requested, at, limits).is_ok(),
            within_issuer(&scopes, at, &Scopes::of(requested.iter().copied()), at)
        );
    }

    /// Secrets that count or repeat a half are never taken for random ones.
    #[test]
    fn patterns_do_not_look_random(start in any::<u8>(), step in any::<u8>(), half in any::<[u8; 16]>()) {
        let mut counting = [0_u8; 32];
        let mut value = start;
        for slot in &mut counting {
            *slot = value;
            value = value.wrapping_add(step);
        }
        prop_assert!(!secret_from(counting).looks_random());
        let mut repeated = [0_u8; 32];
        repeated[..16].copy_from_slice(&half);
        repeated[16..].copy_from_slice(&half);
        prop_assert!(!secret_from(repeated).looks_random());
    }

    /// A secret from a random source is accepted: one in 10^18 is not, which no run ever meets.
    #[test]
    fn a_random_secret_looks_random(bytes in proptest::array::uniform32(any::<u8>())) {
        prop_assert!(secret_from(bytes).looks_random());
    }

    /// Whatever text of up to 32 digits is repeated, and wherever the last repetition is cut off.
    #[test]
    fn a_repeated_text_does_not_look_random(unit in "[0-9a-f]{1,32}") {
        let text: String = unit.chars().cycle().take(64).collect();
        let secret = ApiSecret::parse(format!("sct_{text}").as_bytes()).unwrap();
        prop_assert!(!secret.looks_random());
    }

    /// The documented example with any few digits replaced is refused; a random secret, which
    /// differs nearly everywhere, is not taken for it.
    #[test]
    fn an_edited_example_does_not_look_random(
        edits in prop::collection::vec((0_usize..64, "[0-9a-f]"), 0..=8),
    ) {
        let mut text: Vec<char> = ApiSecret::documented_example().token().to_hex().chars().collect();
        for (index, digit) in edits {
            text[index] = digit.chars().next().unwrap();
        }
        let text: String = text.into_iter().collect();
        let secret = ApiSecret::parse(format!("sct_{text}").as_bytes()).unwrap();
        prop_assert!(!secret.looks_random());
    }

    /// A stored list with entries of a newer build grants exactly what its known entries grant.
    #[test]
    fn unknown_stored_scopes_grant_nothing(
        known in permissions(),
        unknown in prop::collection::vec("[a-z]{1,8}:(read|write|admin)", 0..4),
    ) {
        let unknown: Vec<String> = unknown.into_iter().filter(|text| Permission::parse(text).is_err()).collect();
        let mut texts: Vec<String> = known.iter().map(ToString::to_string).collect();
        texts.extend(unknown.iter().cloned());
        texts.sort();
        let (scopes, skipped) = Scopes::parse_stored(texts.iter().map(String::as_str));
        prop_assert_eq!(scopes, Scopes::of(known));
        prop_assert_eq!(skipped, !unknown.is_empty());
    }

    /// Transitive: a grandchild within its parent, which is within the grandparent, is within
    /// the grandparent, so narrowing one token only has to look at its direct children.
    #[test]
    fn being_within_an_issuer_is_transitive(
        a in permissions(),
        b in permissions(),
        c in permissions(),
        a_expiry in prop::option::of(0_i64..1000),
        b_expiry in prop::option::of(0_i64..1000),
        c_expiry in prop::option::of(0_i64..1000),
    ) {
        let (a, b, c) = (Scopes::of(a), Scopes::of(b), Scopes::of(c));
        if within_issuer(&b, b_expiry, &a, a_expiry) && within_issuer(&c, c_expiry, &b, b_expiry) {
            prop_assert!(within_issuer(&c, c_expiry, &a, a_expiry));
        }
    }

    /// Whatever `check_grant` lets a token issue lies within that token.
    #[test]
    fn what_a_token_may_issue_lies_within_it(
        owner in role(),
        own in permissions(),
        requested in permissions(),
        target in role(),
        own_expiry in prop::option::of(1_i64..1000),
        requested_expiry in prop::option::of(1_i64..1000),
    ) {
        let scopes = Scopes::of(own);
        let has = effective(&Subject::Token { owner: person(owner), scopes: &scopes });
        let expires_at = own_expiry.map(|offset| NOW.saturating_add(offset.saturating_mul(DAY_MS)));
        let issuer = Issuer::Token { has: &has, expires_at };
        let limits = GrantLimits { now: NOW, admin_max_ms: 2000 * DAY_MS };
        let requested_at = requested_expiry.map(|offset| NOW.saturating_add(offset.saturating_mul(DAY_MS)));
        if check_grant(&issuer, target, &requested, requested_at, limits).is_ok() {
            prop_assert!(within_issuer(&scopes, expires_at, &Scopes::of(requested.iter().copied()), requested_at));
        }
    }
}
