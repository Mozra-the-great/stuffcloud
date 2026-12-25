//! Property tests of the second factor (A-05): base32, TOTP, recovery codes, what a person
//! types and the step-up window.

#![expect(
    clippy::arithmetic_side_effects,
    reason = "test code: the generated inputs are bounded so the sums cannot overflow"
)]

use proptest::prelude::*;
use stuffcloud_core::base32;
use stuffcloud_core::recovery::{CODE_BYTES, RecoveryCode};
use stuffcloud_core::second_factor::{
    CAP_WINDOW_MS, CAP_WRONG_CODES, FAILURE_WAIT_MAX_MS, FREE_FAILURES, FailureAlert,
    LOCK_AFTER_FAILURES, PENDING_TOTP_TTL_MS, STEP_UP_MS, SecondFactor, Standing, alert, in_window,
    next_failures, pending_totp_expired, pending_totp_expires_at, standing, step_up_active,
};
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

/// What can happen to the count of wrong second factors of an account.
#[derive(Debug, Clone, Copy)]
enum Event {
    /// A wrong second factor.
    Wrong,
    /// A right password and nothing more (the login stopped at the challenge).
    PasswordOnly,
    /// A right code or recovery code.
    Right,
    /// A restart of the app (the count is stored, so nothing changes).
    Restart,
}

fn event() -> impl Strategy<Value = Event> {
    prop_oneof![
        6 => Just(Event::Wrong),
        2 => Just(Event::PasswordOnly),
        1 => Just(Event::Right),
        1 => Just(Event::Restart),
    ]
}

proptest! {
    #[test]
    fn the_count_only_grows_until_a_right_second_factor_resets_it(
        events in prop::collection::vec(event(), 0..200),
    ) {
        let mut count = 0_u32;
        let mut alerts_since_reset = 0;
        for event in events {
            let before = count;
            match event {
                Event::Wrong => {
                    count = next_failures(count);
                    prop_assert!(count >= before);
                    if before < LOCK_AFTER_FAILURES {
                        prop_assert_eq!(count, before + 1);
                    } else {
                        prop_assert_eq!(count, LOCK_AFTER_FAILURES);
                    }
                    alerts_since_reset += usize::from(alert(before, count).is_some());
                }
                Event::PasswordOnly | Event::Restart => prop_assert_eq!(count, before),
                Event::Right => {
                    count = 0;
                    alerts_since_reset = 0;
                }
            }
            prop_assert!(count <= LOCK_AFTER_FAILURES);
            // However long the attack, the owner hears of it at most twice between two right codes.
            prop_assert!(alerts_since_reset <= 2);
        }
    }

    #[test]
    fn the_standing_never_gets_better_with_more_failures(
        failures in 0_u32..40,
        last in 0_i64..4_000_000_000_000,
        later in 0_i64..100_000_000,
    ) {
        let now = last + later;
        let rank = |standing: Standing| match standing {
            Standing::Open => 0,
            Standing::Paused { .. } => 1,
            Standing::Locked => 2,
        };
        // One more failure at the same moment is never a better standing.
        prop_assert!(
            rank(standing(next_failures(failures), now, now)) >= rank(standing(failures, now, now))
        );
        // The wait of a paused account is within the rule and ends with time.
        if let Standing::Paused { wait_ms } = standing(failures, last, now) {
            prop_assert!((1..=FAILURE_WAIT_MAX_MS).contains(&wait_ms));
            prop_assert!(failures > FREE_FAILURES && failures < LOCK_AFTER_FAILURES);
            prop_assert_eq!(standing(failures, last, now + wait_ms), Standing::Open);
            prop_assert_eq!(
                standing(failures, last, now + wait_ms - 1),
                Standing::Paused { wait_ms: 1 }
            );
        }
        // Free failures are open, the lock is locked, whatever the time.
        if failures <= FREE_FAILURES {
            prop_assert_eq!(standing(failures, last, now), Standing::Open);
        }
        if failures >= LOCK_AFTER_FAILURES {
            prop_assert_eq!(standing(failures, last, now), Standing::Locked);
        }
    }

    /// The rolling window is the naive count of wrong codes younger than a day, whatever the
    /// order and the times (also times after `now`, a clock that went back), and its wait is
    /// the exact moment at which the count falls below the cap.
    #[test]
    fn the_window_is_the_count_of_the_last_day_and_its_wait_is_exact(
        times in prop::collection::vec(0_i64..4_000_000_000_000, 0..30),
        now in 0_i64..4_000_000_000_000,
    ) {
        // A time after `now` counts like `now`.
        let counted = |at: i64| {
            times.iter().filter(|time| (**time).min(now) > at - CAP_WINDOW_MS).count()
        };
        let window = in_window(&times, now);
        prop_assert_eq!(window.count, counted(now));
        prop_assert_eq!(window.wait_ms.is_some(), counted(now) >= CAP_WRONG_CODES);
        if let Some(wait) = window.wait_ms {
            prop_assert!((1..=CAP_WINDOW_MS).contains(&wait));
            // Still capped one millisecond before the wait ends, free at its end.
            prop_assert!(counted(now + wait - 1) >= CAP_WRONG_CODES);
            prop_assert!(counted(now + wait) < CAP_WRONG_CODES);
        }
        // The order of the times does not matter.
        let mut reversed = times.clone();
        reversed.reverse();
        prop_assert_eq!(in_window(&reversed, now), window);
    }

    /// A wrong code that is a day old or older changes nothing, and one more wrong code now never
    /// lifts a cap: time is the only way out.
    #[test]
    fn the_window_forgets_only_with_time(
        times in prop::collection::vec(0_i64..4_000_000_000_000, 0..30),
        now in 4_000_000_000_000_i64..5_000_000_000_000,
        old in 0_i64..4_000_000_000_000,
    ) {
        let before = in_window(&times, now);
        let mut with_old = times.clone();
        with_old.push(now - CAP_WINDOW_MS - old % 1_000_000);
        prop_assert_eq!(in_window(&with_old, now), before);
        let mut with_new = times;
        with_new.push(now);
        let after = in_window(&with_new, now);
        prop_assert_eq!(after.count, before.count + 1);
        prop_assert!(before.wait_ms.is_none() || after.wait_ms.is_some());
        if let (Some(then), Some(later)) = (before.wait_ms, after.wait_ms) {
            prop_assert!(later >= then);
        }
    }

    #[test]
    fn an_alert_is_only_for_a_crossing(before in 0_u32..40, step in 0_u32..3) {
        let after = next_failures(before).min(before + step);
        match alert(before, after) {
            Some(FailureAlert::Paused) => {
                prop_assert!(before <= FREE_FAILURES && after > FREE_FAILURES);
                prop_assert!(after < LOCK_AFTER_FAILURES);
            }
            Some(FailureAlert::Locked) => {
                prop_assert!(before < LOCK_AFTER_FAILURES && after >= LOCK_AFTER_FAILURES);
            }
            None => {
                let locks = before < LOCK_AFTER_FAILURES && after >= LOCK_AFTER_FAILURES;
                let pauses = before <= FREE_FAILURES && after > FREE_FAILURES;
                prop_assert!(!locks);
                prop_assert!(!pauses);
            }
        }
    }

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

proptest! {
    /// A pending authenticator is good for exactly [`PENDING_TOTP_TTL_MS`] from its start: the
    /// moment it expires is the first one that is too late, nothing before it is, and once it has
    /// expired it stays expired (nothing but a clock that went back revives it). Before its start it is
    /// good for the tolerance of the clock and no longer.
    #[test]
    fn a_pending_authenticator_lives_exactly_fifteen_minutes(
        started in 0_i64..4_000_000_000_000,
        offset in 0_i64..2_000_000,
        back in 0_i64..200_000,
    ) {
        let ends = pending_totp_expires_at(started);
        prop_assert_eq!(ends, started + PENDING_TOTP_TTL_MS);
        prop_assert!(!pending_totp_expired(started, ends - 1));
        prop_assert!(pending_totp_expired(started, ends));
        prop_assert!(pending_totp_expired(started, ends + offset));
        prop_assert_eq!(
            pending_totp_expired(started, started + offset),
            offset >= PENDING_TOTP_TTL_MS
        );
        prop_assert_eq!(pending_totp_expired(started, started - back), back > 60_000);
    }
}
