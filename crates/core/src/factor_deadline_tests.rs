//! Tests of [`crate::factor_deadline`]: both sides of each boundary. Sequences of changes are in `tests/factor_deadline_properties.rs`.

use super::*;

const LENGTH: i64 = 30 * DAY_MS;

fn running(used: i64, since: i64) -> FactorTime {
    FactorTime {
        length: LENGTH,
        used,
        counting: Counting::Since(since),
    }
}

fn stopped(used: i64, since: i64) -> FactorTime {
    FactorTime {
        counting: Counting::StoppedSince(since),
        ..running(used, 0)
    }
}

#[test]
fn the_time_is_over_when_all_of_it_was_counted() {
    let time = FactorTime::begin(LENGTH, 500);
    assert_eq!(time, running(0, 500));
    for (shows, left) in [
        (0, LENGTH),
        (500, LENGTH),
        (501, LENGTH - 1),
        (500 + LENGTH - 1, 1),
        (500 + LENGTH, 0),
        (500 + LENGTH + 1, 0),
        (i64::MAX, 0),
    ] {
        assert_eq!(time.left(shows), left, "{shows}");
        assert_eq!(time.is_over(shows), left == 0, "{shows}");
    }
    assert_eq!(running(LENGTH - 5, 500).left(504), 1);
    assert!(running(LENGTH - 5, 500).is_over(505));
}

#[test]
fn a_count_that_is_stopped_stands_still() {
    assert_eq!(stopped(5, 500).left(i64::MAX), LENGTH - 5);
    assert!(!stopped(LENGTH - 1, 500).is_over(i64::MAX));
    assert!(stopped(LENGTH, 500).is_over(500));
}

#[test]
fn the_reminder_comes_a_week_before_or_at_half_of_a_short_time() {
    let at = |left: i64| running(0, 0).reminds(LENGTH - left);
    assert!(!at(REMINDER_MS + 1));
    assert!(at(REMINDER_MS));
    assert!(at(1));
    assert!(!at(0), "too late");
    assert!(!stopped(LENGTH - 1, 0).reminds(0), "nothing runs");
    let short = FactorTime::begin(2 * DAY_MS, 0);
    assert!(!short.reminds(DAY_MS - 1));
    assert!(short.reminds(DAY_MS));
}

#[test]
fn a_count_begins_with_the_first_look_that_finds_something_lacking() {
    assert_eq!(FactorTime::look(None, false, LENGTH, 0, 7), None);
    assert_eq!(
        FactorTime::look(None, true, LENGTH, 0, 7),
        Some(FactorTime::begin(LENGTH, 7))
    );
}

#[test]
fn a_look_that_finds_nothing_new_changes_nothing() {
    for time in [running(5, 500), running(0, 0), running(LENGTH, 500)] {
        assert_eq!(
            FactorTime::look(Some(time), true, LENGTH, 600, 700),
            Some(time)
        );
    }
    let time = stopped(5, 500);
    assert_eq!(
        FactorTime::look(Some(time), false, LENGTH, 600, 700),
        Some(time)
    );
}

#[test]
fn a_count_stops_and_goes_on_with_the_rest() {
    let halt = FactorTime::look(Some(running(5, 500)), false, LENGTH, 600, 700);
    assert_eq!(halt, Some(stopped(205, 700)));
    let on = FactorTime::look(halt, true, LENGTH, 800, 900);
    assert_eq!(on, Some(running(205, 900)));
    // More than there is cannot be used up.
    let over = FactorTime::look(Some(running(5, 0)), false, LENGTH, 0, 2 * LENGTH);
    assert_eq!(over, Some(stopped(LENGTH, 2 * LENGTH)));
    assert_eq!(
        FactorTime::look(over, true, LENGTH, 0, 2 * LENGTH + 1),
        Some(running(LENGTH, 2 * LENGTH + 1)),
        "a factor for a moment gives nothing back"
    );
}

#[test]
fn a_whole_time_without_lacking_anything_gives_it_anew() {
    let time = Some(stopped(LENGTH, 500));
    for lacks in [false, true] {
        let just_before = FactorTime::look(time, lacks, LENGTH, 0, 500 + LENGTH - 1).unwrap();
        assert!(just_before.is_over(500 + LENGTH - 1));
    }
    let end = 500 + LENGTH;
    assert_eq!(FactorTime::look(time, false, LENGTH, 0, end), None);
    assert_eq!(
        FactorTime::look(time, true, LENGTH, 0, end),
        Some(FactorTime::begin(LENGTH, end))
    );
}

#[test]
fn a_longer_time_counts_for_who_is_not_over_it_and_a_shorter_one_for_nobody() {
    let changed = |time: FactorTime, length: i64, was: i64| {
        FactorTime::look(Some(time), true, length, was, was)
            .unwrap()
            .length
    };
    let time = running(0, 0);
    assert_eq!(changed(time, LENGTH + 1, LENGTH - 1), LENGTH + 1);
    assert_eq!(changed(time, LENGTH + 1, LENGTH), LENGTH, "over is over");
    assert_eq!(changed(time, LENGTH - 1, 0), LENGTH);
    assert_eq!(changed(stopped(5, 0), LENGTH + 1, 0), LENGTH + 1);
    // The app did not run when the time was made longer: the clock of before decides.
    assert_eq!(
        FactorTime::look(
            Some(time),
            true,
            2 * LENGTH,
            LENGTH - 1,
            LENGTH + DAY_MS / 24
        )
        .map(|time| time.length),
        Some(2 * LENGTH)
    );
}

#[test]
fn the_end_counts_from_the_last_look_when_that_was_a_moment_ago() {
    const NOW: i64 = 1_800_000_000_000;
    for (read_at, from) in [
        (None, NOW),
        (Some(NOW), NOW),
        (Some(NOW - 60_000), NOW - 60_000),
        (Some(NOW - MAX_GRACE_STEP_MS), NOW - MAX_GRACE_STEP_MS),
        (Some(NOW - MAX_GRACE_STEP_MS - 1), NOW),
        (Some(NOW + 1), NOW),
    ] {
        assert_eq!(until(7, read_at, NOW), from + 7, "{read_at:?}");
    }
}
