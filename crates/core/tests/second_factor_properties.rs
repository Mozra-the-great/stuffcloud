//! Property tests of the second factor (A-05): base32, TOTP, recovery codes, what a person
//! types and the step-up window.

#![expect(
    clippy::arithmetic_side_effects,
    reason = "test code: the generated inputs are bounded so the sums cannot overflow"
)]

use proptest::prelude::*;
use stuffcloud_core::base32;
use stuffcloud_core::recovery::{CODE_BYTES, RecoveryCode};
use stuffcloud_core::second_factor::{STEP_UP_MS, SecondFactor, step_up_active};
use stuffcloud_core::totp::{
    Code, DIGITS, DRIFT_STEPS, SECRET_BYTES, SECRET_TEXT_LEN, Secret, code_at, provisioning_uri,
    step_at, verify,
};

/// A time in seconds with room for the window on both sides.
fn seconds() -> impl Strategy<Value = i64> {
    0_i64..4_000_000_000
}

fn secret() -> impl Strategy<Value = Secret> {
    any::<[u8; SECRET_BYTES]>().prop_map(Secret::from_bytes)
}

proptest! {
    #[test]
    fn base32_round_trips(bytes in prop::collection::vec(any::<u8>(), 0..64)) {
        let text = base32::encode(&bytes);
        prop_assert!(text.bytes().all(|b| b.is_ascii_uppercase() || (b'2'..=b'7').contains(&b)));
        prop_assert_eq!(text.len(), (bytes.len() * 8).div_ceil(5));
        prop_assert_eq!(base32::decode(&text), Some(bytes));
    }

    #[test]
    fn an_accepted_base32_text_is_canonical(text in "[A-Z2-7a-z0-9=]{0,40}") {
        if let Some(bytes) = base32::decode(&text) {
            prop_assert_eq!(base32::encode(&bytes), text);
        }
    }

    #[test]
    fn a_code_of_a_step_is_stable_and_has_six_digits(secret in secret(), step in any::<u64>()) {
        let code = code_at(&secret, step);
        prop_assert_eq!(code_at(&secret, step), code);
        prop_assert!(code.value() < 1_000_000);
        let text = code.to_string();
        prop_assert_eq!(text.len(), DIGITS);
        prop_assert_eq!(Code::parse(&text), Ok(code));
    }

    #[test]
    fn the_current_code_verifies_once(secret in secret(), now in seconds()) {
        let step = step_at(now);
        let code = code_at(&secret, u64::try_from(step).unwrap());
        // A code that another step of these windows gives too is a collision of 1 in a
        // million; the property is about the code of one step.
        for other in [step - 1, step + 1, step + 2, step + 3] {
            prop_assume!(other < 0 || code_at(&secret, u64::try_from(other).unwrap()) != code);
        }
        let accepted = verify(&secret, now, code, None);
        prop_assert_eq!(accepted, Some(step));
        // The same code is refused from then on, in the window of its own step and in the
        // next two.
        for later in [now, now + 30, now + 60] {
            prop_assert_eq!(verify(&secret, later, code, accepted), None);
        }
    }

    #[test]
    fn verify_agrees_with_a_plain_model(
        secret in secret(),
        now in seconds(),
        random in 0_u32..1_000_000,
        offset in -2_i64..=2,
        from_the_key in any::<bool>(),
        last in prop::option::of(0_i64..140_000_000),
    ) {
        let step = step_at(now);
        // Half of the submissions are the code of a step near the window, so every branch of
        // the check is reached.
        let submitted = match u64::try_from(step + offset) {
            Ok(counter) if from_the_key => code_at(&secret, counter),
            _ => Code::parse(&format!("{random:06}")).unwrap(),
        };
        let matching: Vec<i64> = (step - DRIFT_STEPS..=step + DRIFT_STEPS)
            .filter(|candidate| {
                *candidate >= 0 && code_at(&secret, u64::try_from(*candidate).unwrap()) == submitted
            })
            .collect();
        let expected = matching
            .last()
            .copied()
            .filter(|found| last.is_none_or(|last| *found > last));
        prop_assert_eq!(verify(&secret, now, submitted, last), expected);
    }

    #[test]
    fn a_code_from_outside_the_window_does_not_verify(
        secret in secret(),
        now in seconds(),
        far in 2_i64..1000,
        before in any::<bool>(),
    ) {
        let step = step_at(now);
        let target = if before { step - far } else { step + far };
        prop_assume!(target >= 0);
        let code = code_at(&secret, u64::try_from(target).unwrap());
        let window: Vec<_> = (step - DRIFT_STEPS..=step + DRIFT_STEPS)
            .filter(|candidate| *candidate >= 0)
            .map(|candidate| code_at(&secret, u64::try_from(candidate).unwrap()))
            .collect();
        // Unless the code happens to be the same as one inside the window.
        prop_assume!(!window.contains(&code));
        prop_assert_eq!(verify(&secret, now, code, None), None);
    }

    #[test]
    fn a_secret_round_trips_through_its_text(bytes in any::<[u8; SECRET_BYTES]>()) {
        let secret = Secret::from_bytes(bytes);
        let text = secret.to_base32();
        prop_assert_eq!(text.len(), SECRET_TEXT_LEN);
        prop_assert_eq!(Secret::parse(&text).unwrap().to_base32(), text);
    }

    #[test]
    fn any_text_parses_or_is_refused_without_panicking(text in "\\PC{0,40}") {
        let _ = Code::parse(&text);
        let _ = RecoveryCode::parse(&text);
        let _ = Secret::parse(&text);
        let _ = SecondFactor::parse(&text);
        let _ = base32::decode(&text);
    }

    #[test]
    fn six_digits_are_a_code_and_nothing_else_is(text in "[0-9 ]{0,20}") {
        let digits: String = text.chars().filter(|c| *c != ' ').collect();
        let parsed = Code::parse(&text);
        prop_assert_eq!(
            parsed.is_ok(),
            text.len() <= 16 && digits.len() == DIGITS
        );
        if let Ok(code) = parsed {
            prop_assert_eq!(code.to_string(), digits);
        }
    }

    #[test]
    fn recovery_codes_round_trip_and_differ(a in any::<[u8; CODE_BYTES]>(), b in any::<[u8; CODE_BYTES]>()) {
        let first = RecoveryCode::from_bytes(a);
        let text = first.to_text();
        prop_assert_eq!(text.len(), 19);
        prop_assert_eq!(RecoveryCode::parse(&text), Ok(first.clone()));
        let second = RecoveryCode::from_bytes(b);
        prop_assert_eq!(first == second, a == b);
        prop_assert_eq!(first.to_text() == second.to_text(), a == b);
    }

    #[test]
    fn typed_recovery_codes_ignore_case_spaces_and_hyphens(
        bytes in any::<[u8; CODE_BYTES]>(),
        lower in prop::collection::vec(any::<bool>(), 19),
        glue in prop::sample::select(vec!["", " ", "-", " - "]),
    ) {
        let code = RecoveryCode::from_bytes(bytes);
        let symbols: Vec<char> = code.to_text().chars().filter(|c| *c != '-').collect();
        let typed: String = symbols
            .iter()
            .enumerate()
            .map(|(index, symbol)| {
                let symbol = if lower[index] { symbol.to_ascii_lowercase() } else { *symbol };
                if index % 4 == 3 && index < 15 { format!("{symbol}{glue}") } else { symbol.to_string() }
            })
            .collect();
        prop_assert_eq!(RecoveryCode::parse(&typed), Ok(code));
    }

    #[test]
    fn a_second_factor_is_a_code_xor_a_recovery_code(
        digits in 0_u32..1_000_000,
        bytes in any::<[u8; CODE_BYTES]>(),
    ) {
        let code = format!("{digits:06}");
        prop_assert!(matches!(SecondFactor::parse(&code), Ok(SecondFactor::Totp(_))));
        let recovery = RecoveryCode::from_bytes(bytes).to_text();
        prop_assert!(matches!(SecondFactor::parse(&recovery), Ok(SecondFactor::Recovery(_))));
    }

    #[test]
    fn a_step_up_counts_for_exactly_its_window(at in 0_i64..1_000_000_000_000, delta in -1_000_000_i64..1_000_000) {
        let now = at + delta;
        prop_assert_eq!(
            step_up_active(Some(at), now),
            (0..STEP_UP_MS).contains(&delta)
        );
        prop_assert!(!step_up_active(None, now));
    }

    #[test]
    fn the_provisioning_uri_has_five_parameters_whatever_the_names(
        issuer in "\\PC{0,30}",
        account in "\\PC{0,30}",
        secret in secret(),
    ) {
        let uri = provisioning_uri(&issuer, &account, &secret);
        let rest = uri.strip_prefix("otpauth://totp/").unwrap();
        let (label, query) = rest.split_once('?').unwrap();
        // The label has exactly one literal colon; the names cannot add another one, a
        // parameter, a fragment or a space.
        prop_assert_eq!(label.matches(':').count(), 1);
        prop_assert!(!label.contains(['/', '?', '#', '&', '=', ' ']));
        let parameters: Vec<&str> = query.split('&').collect();
        prop_assert_eq!(parameters.len(), 5);
        prop_assert!(parameters[0].starts_with("secret="));
        prop_assert!(parameters[1].starts_with("issuer="));
        prop_assert_eq!(&parameters[2..], ["algorithm=SHA1", "digits=6", "period=30"]);
        prop_assert!(!query.contains(['#', ' ']));
    }
}
