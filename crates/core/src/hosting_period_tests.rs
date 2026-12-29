//! Tests of [`crate::hosting_period`].

use super::*;

const NOW: i64 = 1_800_000_000_000;
const DAY: i64 = 86_400_000;

/// Both clocks run well: the second one began at 0 when the first showed [`NOW`].
fn at(passed: i64) -> Reading {
    Reading {
        now: NOW.saturating_add(passed),
        shows: passed,
    }
}

/// The app did not run, so only the time of day went on.
fn unseen(passed: i64) -> Reading {
    Reading {
        now: NOW.saturating_add(passed),
        shows: 0,
    }
}

fn lost() -> HostingPeriod {
    HostingPeriod::lose(None, at(0))
}

fn over_after(period: HostingPeriod) -> Option<i64> {
    match period.right {
        Right::Lost { over_after, .. } => over_after,
        Right::Back { .. } => None,
    }
}

#[test]
fn the_numbers() {
    assert_eq!(STAYS_ONLINE_MS, 604_800_000);
    assert_eq!(CLOCK_SLACK_MS, 86_400_000);
    assert_eq!(CLOCK_STEP_MS, 60_000);
}

#[test]
fn the_causes_have_names() {
    let names: Vec<&str> = LossCause::ALL.map(LossCause::as_str).to_vec();
    assert_eq!(names, ["zone", "role", "unknown"]);
    for cause in LossCause::ALL {
        assert_eq!(LossCause::from_stored(cause.as_str()), cause);
        assert_eq!(serde_json::to_value(cause).unwrap(), cause.as_str());
    }
    assert_eq!(LossCause::from_stored("Zone"), LossCause::Unknown);
}

#[test]
fn a_site_stays_for_seven_days_and_not_a_moment_longer() {
    let period = lost();
    assert_eq!(period.until(), Some(NOW + 7 * DAY));
    assert!(!period.is_over());
    let before = period.look(at(7 * DAY - 1), Some(NOW));
    assert_eq!(before, period);
    let over = period.look(at(7 * DAY), Some(NOW + 7 * DAY - 60_000));
    assert!(over.is_over());
    assert_eq!(over_after(over), Some(NOW + 7 * DAY - 60_000));
    assert_eq!(over.until(), Some(NOW + 7 * DAY));
}

#[test]
fn it_is_over_too_when_the_app_did_not_run() {
    assert!(!lost().look(unseen(7 * DAY - 1), None).is_over());
    let over = lost().look(unseen(7 * DAY), Some(NOW - DAY));
    // The look before was before the right was lost.
    assert_eq!(over_after(over), Some(NOW));
    assert_eq!(over_after(lost().look(unseen(9 * DAY), None)), Some(NOW));
}

#[test]
fn a_start_in_the_future_ends_by_the_running_clock() {
    let start = Reading {
        now: NOW + 1000 * DAY,
        shows: 5,
    };
    let period = HostingPeriod::lose(None, start);
    let look = |passed: i64| {
        period.look(
            Reading {
                now: NOW + passed,
                shows: 5 + passed,
            },
            None,
        )
    };
    assert!(!look(8 * DAY - 1).is_over());
    let over = look(8 * DAY);
    // Whatever the time of day says, it does not come back.
    assert_eq!(over_after(over), period.until());
    for now in [
        0,
        NOW,
        NOW + 1000 * DAY,
        NOW + 1007 * DAY - 1,
        NOW + 2000 * DAY,
    ] {
        let at = Reading {
            now,
            shows: 5 + 8 * DAY,
        };
        assert_eq!(over.look(at, Some(NOW)), over, "{now}");
    }
}

#[test]
fn a_clock_that_was_ahead_is_made_good() {
    let last = NOW + 2 * DAY;
    let over = lost().look(
        Reading {
            now: NOW + 400 * DAY,
            shows: 2 * DAY,
        },
        Some(last),
    );
    assert_eq!(over_after(over), Some(last));
    let look = |now: i64| {
        over.look(
            Reading {
                now,
                shows: 2 * DAY + 1,
            },
            Some(NOW + 400 * DAY),
        )
    };
    // One that is behind brings nothing back.
    assert!(look(0).is_over());
    assert!(look(last - 1).is_over());
    assert_eq!(look(last), lost());
    assert_eq!(look(NOW + 7 * DAY - 1), lost());
    assert!(look(NOW + 7 * DAY).is_over());
}

#[test]
fn a_clock_that_was_ahead_brings_nothing_back_that_the_running_one_has_ended() {
    let over = lost().look(at(7 * DAY), Some(NOW + 6 * DAY));
    let back = |shows: i64| {
        over.look(
            Reading {
                now: NOW + 6 * DAY,
                shows,
            },
            None,
        )
    };
    assert!(!back(8 * DAY - 1).is_over());
    assert!(back(8 * DAY).is_over());
}

#[test]
fn a_right_that_comes_and_goes_uses_the_time_up_once() {
    let back = lost().give_back(at(3 * DAY));
    assert_eq!(back.used, 3 * DAY);
    let right = Right::Back {
        at: NOW + 3 * DAY,
        seen: 3 * DAY,
    };
    assert_eq!(back.right, right);
    assert_eq!(back.until(), None);
    assert!(!back.is_over());
    assert_eq!(back.look(at(100 * DAY), None), back);
    assert_eq!(back.give_back(at(4 * DAY)), back);

    let again = HostingPeriod::lose(Some(back), at(5 * DAY));
    assert_eq!(again.until(), Some(NOW + 9 * DAY));
    let back = again.give_back(at(6 * DAY));
    assert_eq!(back.used, 4 * DAY);
}

#[test]
fn whoever_had_the_right_for_a_whole_period_gets_a_new_one() {
    let back = lost().give_back(at(3 * DAY));
    assert!(back.goes_on(NOW + 10 * DAY - 1));
    assert!(!back.goes_on(NOW + 10 * DAY));
    let late = HostingPeriod::lose(Some(back), at(10 * DAY - 1));
    assert_eq!(late.used, 3 * DAY);
    assert_eq!(late.until(), Some(NOW + 14 * DAY - 1));
    let new = HostingPeriod::lose(Some(back), at(10 * DAY));
    assert_eq!(new.used, 0);
    assert_eq!(new.until(), Some(NOW + 17 * DAY));
    // Behind the clock of before: it was not long.
    assert!(back.goes_on(0));
}

#[test]
fn what_was_used_up_is_offline_at_once_when_the_right_goes_again() {
    let over = lost().look(at(7 * DAY), None);
    let back = over.give_back(at(7 * DAY));
    assert_eq!(back.used, STAYS_ONLINE_MS);
    let again = HostingPeriod::lose(Some(back), at(8 * DAY));
    assert!(again.is_over());
    assert_eq!(again.until(), Some(NOW + 8 * DAY));
    // No clock brings it back.
    for now in [0, NOW, NOW + 8 * DAY - 1, NOW + 8 * DAY] {
        assert!(again.look(Reading { now, shows: 0 }, None).is_over());
    }
}

#[test]
fn one_that_is_over_has_used_everything_whatever_the_clock_says_at_the_return() {
    let over = lost().look(at(7 * DAY), None);
    assert_eq!(over.give_back(unseen(0)).used, STAYS_ONLINE_MS);
}

#[test]
fn the_running_clock_counts_at_the_return_too() {
    let clock = |now: i64, shows: i64| lost().give_back(Reading { now, shows }).used;
    // The time of day went back; the other clock knows better, except for its slack.
    assert_eq!(clock(NOW - 5, 4 * DAY), 3 * DAY);
    assert_eq!(clock(NOW - 5, 5), 0);
    assert_eq!(clock(NOW + DAY, 4 * DAY), 3 * DAY);
    assert_eq!(clock(NOW + 100 * DAY, 0), STAYS_ONLINE_MS);
}

#[test]
fn a_right_that_is_lost_stays_lost_as_it_is() {
    let period = lost();
    assert!(period.goes_on(NOW + 100 * DAY));
    assert_eq!(HostingPeriod::lose(Some(period), at(3 * DAY)), period);
}

/// The earliest time that can be right: not after what the running clock has counted, and not after the look before.
#[test]
fn an_end_can_be_taken_back_from_what_both_clocks_allow() {
    let end = |shows: i64, last: i64| {
        let now = NOW + 8 * DAY;
        over_after(lost().look(Reading { now, shows }, Some(NOW + last)))
    };
    assert_eq!(end(2 * DAY, 6 * DAY), Some(NOW + 2 * DAY));
    assert_eq!(end(6 * DAY, 2 * DAY), Some(NOW + 2 * DAY));
    // A look after the end was wrong, and the running clock can have counted an hour too much.
    assert_eq!(end(7 * DAY + 1, 9 * DAY), Some(NOW + 7 * DAY));
    assert_eq!(end(-5, 6 * DAY), Some(NOW));
}

#[test]
fn a_return_in_the_future_is_corrected() {
    let year = Reading {
        now: NOW + 365 * DAY,
        shows: 2 * DAY,
    };
    let back = lost().give_back(year);
    assert_eq!(back.used, STAYS_ONLINE_MS);
    // As long as the clock may be right, it stays.
    assert_eq!(back.look(year, None), back);
    let step = Reading {
        now: year.now - 60_000,
        ..year
    };
    assert_eq!(back.look(step, None), back);
    let right = Reading {
        now: year.now - 60_001,
        shows: 2 * DAY,
    };
    let corrected = HostingPeriod {
        used: 2 * DAY,
        right: Right::Back {
            at: right.now,
            seen: 2 * DAY,
        },
    };
    assert_eq!(back.look(right, None), corrected);
    // A loss that comes before any look.
    assert_eq!(HostingPeriod::lose(Some(back), right).used, 2 * DAY);
}

/// What was used up before counts in both, and the smaller number is never the larger one.
#[test]
fn what_the_running_clock_has_seen_is_never_more_than_what_was_used() {
    let seen = |period: HostingPeriod| match period.right {
        Right::Back { seen, .. } => seen,
        Right::Lost { .. } => panic!("it is not back"),
    };
    let first = lost().give_back(at(DAY));
    let again = HostingPeriod::lose(Some(first), at(2 * DAY));
    let back = again.give_back(Reading {
        now: NOW + 5 * DAY,
        shows: 3 * DAY,
    });
    assert_eq!((back.used, seen(back)), (4 * DAY, 2 * DAY));
    let fast = Reading {
        now: NOW + DAY,
        shows: DAY + 5,
    };
    assert_eq!(seen(lost().give_back(fast)), DAY);
}

/// The app was off for days, so a clock that is behind looks like one that is right again. The running clock bounds it.
#[test]
fn a_clock_that_is_behind_after_days_without_the_app_is_believed_for_a_while() {
    let over = lost().look(unseen(9 * DAY), Some(NOW));
    let behind = |shows: i64| {
        let now = NOW + 3 * DAY;
        over.look(Reading { now, shows }, None).is_over()
    };
    assert!(over.is_over());
    assert!(!behind(0));
    assert!(!behind(8 * DAY - 1));
    assert!(behind(8 * DAY));
}
