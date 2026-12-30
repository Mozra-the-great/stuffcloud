//! Property tests of the seven days that a site stays online whose owner may no longer host it (#525, ADR 0078).

use proptest::prelude::*;
use stuffcloud_core::hosting_period::{
    CLOCK_SLACK_MS, CLOCK_STEP_MS, HostingPeriod, Reading, STAYS_ONLINE_MS,
};
use stuffcloud_core::site_state::GraceClock;

const START: i64 = 1_800_000_000_000;
const HOUR: i64 = 3_600_000;

/// What an admin does, and how long after the last time.
#[derive(Debug, Clone, Copy)]
enum Step {
    Lose,
    GiveBack,
    Look,
}

fn steps() -> impl Strategy<Value = Vec<(Step, i64, bool)>> {
    let step = prop_oneof![Just(Step::Lose), Just(Step::GiveBack), Just(Step::Look)];
    prop::collection::vec((step, 0..50 * HOUR, any::<bool>()), 1..60)
}

proptest! {
    /// With a right clock: a site is online without the right for seven days at most before its owner had the right for seven
    /// days in one piece, it is never offline while less was used, and `until` is the moment at which that changes.
    #[test]
    fn toggling_never_adds_time(steps in steps()) {
        let mut at = Reading { now: START, shows: 0 };
        let mut period: Option<HostingPeriod> = None;
        let mut last = None;
        // What somebody counts who only watches.
        let (mut without, mut with) = (0_i64, STAYS_ONLINE_MS);
        let mut has = true;
        for (step, passed, runs) in steps {
            at.now = at.now.saturating_add(passed);
            if runs {
                at.shows = at.shows.saturating_add(passed);
            }
            if has {
                with = with.saturating_add(passed);
            } else {
                without = without.saturating_add(passed).min(STAYS_ONLINE_MS);
            }
            match step {
                Step::Lose => {
                    if has && with >= STAYS_ONLINE_MS {
                        without = 0;
                    }
                    has = false;
                    period = Some(HostingPeriod::lose(period, at));
                }
                Step::GiveBack => {
                    if !has {
                        with = 0;
                    }
                    has = true;
                    period = period.map(|period| period.give_back(at));
                }
                Step::Look => {}
            }
            period = period.map(|period| period.look(at, last));
            last = Some(at.now);
            if let Some(period) = period {
                prop_assert_eq!(period.is_over(), !has && without == STAYS_ONLINE_MS);
                prop_assert_eq!(period.until().is_some(), !has);
                prop_assert!((0..=STAYS_ONLINE_MS).contains(&period.used));
                if let Some(until) = period.until().filter(|_until| !period.is_over()) {
                    prop_assert_eq!(until.saturating_sub(at.now), STAYS_ONLINE_MS.saturating_sub(without));
                }
            }
        }
    }

    /// Whatever the time of day shows, before, during and after: once the app has run for the time and the slack, the site is
    /// offline, and no reading brings it back.
    #[test]
    fn no_clock_keeps_a_site_online_for_ever(
        start in any::<i64>(),
        readings in prop::collection::vec((any::<i64>(), 0..=HOUR), 0..400),
        after in prop::collection::vec(any::<i64>(), 1..20),
    ) {
        let mut period = HostingPeriod::lose(None, Reading { now: start, shows: 0 });
        let (mut shows, mut last) = (0_i64, None);
        for (now, passed) in readings {
            shows = shows.saturating_add(passed);
            period = period.look(Reading { now, shows }, last);
            last = Some(now);
        }
        shows = shows.max(STAYS_ONLINE_MS + CLOCK_SLACK_MS);
        for now in after {
            period = period.look(Reading { now, shows }, last);
            prop_assert!(period.is_over());
            last = Some(now);
        }
    }

    /// A clock that was right, showed anything once and is right again leaves everything as it would be without that: nothing is
    /// offline before its time.
    #[test]
    fn one_wrong_reading_is_made_good(
        before in 0..STAYS_ONLINE_MS,
        wrong in any::<i64>(),
        after in 0..2 * STAYS_ONLINE_MS,
    ) {
        let start = Reading { now: START, shows: 0 };
        let lost = HostingPeriod::lose(None, start);
        let good = START.saturating_add(before);
        let period = lost
            .look(Reading { now: good, shows: 0 }, None)
            .look(Reading { now: wrong, shows: HOUR }, Some(good));
        let now = good.saturating_add(after);
        let period = period.look(Reading { now, shows: HOUR }, Some(wrong));
        prop_assert_eq!(period.is_over(), now >= START + STAYS_ONLINE_MS);
    }

    /// The clock shows anything for a while, with a look at each of these times, and is right again: however often it was wrong, and
    /// wherever the end came, the site is online before its time is over and offline after it. Each wrong look can move the
    /// running clock by an hour, so that much later all is well.
    #[test]
    fn many_wrong_readings_are_made_good(
        before in prop::collection::vec(1..=HOUR, 0..170),
        wrong in prop::collection::vec((prop_oneof![any::<i64>(), START..START + 20 * STAYS_ONLINE_MS], 1..=HOUR), 1..15),
        after in 0..2 * STAYS_ONLINE_MS,
    ) {
        let mut clock = GraceClock::default().read(START);
        let mut period = HostingPeriod::lose(None, Reading { now: START, shows: 0 });
        let mut passed = 0_i64;
        let slack = HOUR.saturating_mul(16);
        let looks = before.into_iter().map(|step| (None, step))
            .chain(wrong.into_iter().map(|(now, step)| (Some(now), step)))
            .chain([(None, slack.saturating_add(after))]);
        for (now, step) in looks {
            passed = passed.saturating_add(step);
            let now = now.unwrap_or(START.saturating_add(passed));
            let last = clock.read_at;
            clock = clock.read(now);
            period = period.look(Reading { now, shows: clock.shows }, last);
        }
        prop_assert_eq!(period.is_over(), passed >= STAYS_ONLINE_MS);
    }

    /// The right comes back while the clock shows anything. Once it is right again, no more counts as used up than the running clock has
    /// seen, or than has passed, and seven days with the right give the whole time anew.
    #[test]
    fn a_return_at_any_time_costs_nothing_later(
        ran in 0..STAYS_ONLINE_MS,
        wrong in START + STAYS_ONLINE_MS + CLOCK_STEP_MS..START + 1000 * STAYS_ONLINE_MS,
        looked in any::<bool>(),
    ) {
        let lost = HostingPeriod::lose(None, Reading { now: START, shows: 0 });
        let at = Reading { now: wrong, shows: ran };
        let lost = if looked { lost.look(at, Some(START)) } else { lost };
        let right = Reading { now: START.saturating_add(ran), shows: ran };
        let back = lost.give_back(at).look(right, Some(wrong));
        prop_assert_eq!(back.used, ran);
        let later = Reading { now: right.now.saturating_add(STAYS_ONLINE_MS), shows: ran };
        let again = HostingPeriod::lose(Some(back), later);
        prop_assert_eq!(again.until(), Some(later.now.saturating_add(STAYS_ONLINE_MS)));
    }
}
