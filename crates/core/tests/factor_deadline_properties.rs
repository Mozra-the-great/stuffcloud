//! Property tests of the time that an account has to set up a second factor (#566, ADR 0080).

use proptest::prelude::*;
use stuffcloud_core::factor_deadline::{FactorTime, Need};
use stuffcloud_core::site_state::{GraceClock, MAX_GRACE_STEP_MS};

const DAY: i64 = 86_400_000;
const LENGTH: i64 = 5 * DAY;
/// How long the app waits between two looks.
const PASS: i64 = 60_000;

proptest! {
    /// Whatever is switched on and off, and however often: the time is over exactly when the account has lacked a factor for the whole
    /// time since it last lacked nothing for as long; while it is disabled neither goes on. So nobody adds time without end, and nobody is locked with less.
    #[test]
    fn toggling_adds_no_time_and_takes_none(
        steps in prop::collection::vec((
            prop_oneof![Just(Need::Lacks), Just(Need::LacksDisabled), Just(Need::Met)], 0..DAY
        ), 1..80)
    ) {
        let (mut shows, mut time) = (0_i64, None);
        // What somebody counts who only watches.
        let (mut lacking, mut without_need) = (0_i64, LENGTH);
        let mut before = Need::Met;
        for (need, passed) in steps {
            let was = shows;
            shows = shows.saturating_add(passed);
            match before {
                Need::Lacks => lacking = lacking.saturating_add(passed).min(LENGTH),
                Need::LacksDisabled => {}
                Need::Met => {
                    without_need = without_need.saturating_add(passed);
                    if without_need >= LENGTH {
                        lacking = 0;
                    }
                }
            }
            if before != Need::Met {
                without_need = 0;
            }
            before = need;
            time = FactorTime::look(time, need, LENGTH, was, shows);
            let left = time.map_or(LENGTH, |time| time.left(shows));
            prop_assert_eq!(left, LENGTH.saturating_sub(lacking));
            prop_assert_eq!(time.is_some_and(|time| time.is_over(shows)), lacking >= LENGTH);
        }
    }

    /// Whatever the clock of the device says at one look, nobody loses more than an hour by it, and nobody ever gets less than the
    /// time by the clock that was right.
    #[test]
    fn a_wrong_clock_locks_nobody(
        start in any::<i64>(),
        wrong in prop::collection::vec((0..200_usize, any::<i64>()), 0..5),
    ) {
        let mut clock = GraceClock::default().read(start);
        let mut time = FactorTime::look(None, Need::Lacks, LENGTH, 0, clock.shows);
        let looks: i64 = 200;
        for look in 1..=looks {
            let right = PASS.saturating_mul(look);
            let reading = wrong
                .iter()
                .find(|(at, _reading)| i64::try_from(*at) == Ok(look))
                .map_or(right, |(_at, reading)| *reading);
            let was = clock.shows;
            clock = clock.read(reading);
            time = FactorTime::look(time, Need::Lacks, LENGTH, was, clock.shows);
            // A wrong reading, and the first right one after it, count an hour each at most. So does the wrong start.
            let wrong_ones = i64::try_from(wrong.len()).unwrap().saturating_add(1);
            let most = right.saturating_add(wrong_ones.saturating_mul(2).saturating_mul(MAX_GRACE_STEP_MS));
            let left = time.unwrap().left(clock.shows);
            prop_assert!(left >= LENGTH.saturating_sub(most), "{} left at look {}", left, look);
            prop_assert!(!time.unwrap().is_over(clock.shows));
        }
    }

    /// A change of the length gives nobody less than they were told, and nobody who is over it anything.
    #[test]
    fn a_new_length_takes_nothing_away(
        old in 1..100_i64, new in 1..100_i64, passed in 0..100_i64,
        need in prop_oneof![Just(Need::Lacks), Just(Need::LacksDisabled), Just(Need::Met)]
    ) {
        let days = |count: i64| count.saturating_mul(DAY);
        let time = FactorTime::begin(days(old), 0);
        let shows = days(passed);
        let left = time.left(shows);
        let after = FactorTime::look(Some(time), need, days(new), shows, shows).unwrap();
        if left == 0 {
            prop_assert_eq!(after.left(shows), 0);
        } else {
            prop_assert_eq!(after.left(shows), left.max(days(new).saturating_sub(shows)));
        }
    }
}
