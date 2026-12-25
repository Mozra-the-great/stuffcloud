//! Property tests of the life of a site (H-05): what holds after any sequence of events, at any clock.

use proptest::prelude::*;
use stuffcloud_core::lifetime::End;
use stuffcloud_core::site_state::{
    Event, GraceClock, Life, MAX_GRACE_STEP_MS, Moment, SiteState, Version,
};

/// Small times, so that ends and clocks meet often.
fn time() -> impl Strategy<Value = i64> {
    0..40_i64
}

fn end() -> impl Strategy<Value = End> {
    prop_oneof![Just(End::Never), time().prop_map(End::At)]
}

fn event() -> impl Strategy<Value = Event> {
    prop_oneof![
        1 => Just(Event::StartVersion),
        1 => Just(Event::StartFilling),
        1 => Just(Event::FinishFilling),
        1 => Just(Event::FailFilling),
        1 => Just(Event::DropVersion),
        1 => prop::option::of(end()).prop_map(|end| Event::BeginPublish { end }),
        1 => prop::option::of(end()).prop_map(|end| Event::BeginReplace { end }),
        3 => Just(Event::FinishPublish),
        1 => Just(Event::FailPublish),
        1 => Just(Event::TakeDown),
        1 => Just(Event::PutUp),
        1 => end().prop_map(Event::SetEnd),
        2 => Just(Event::Tick),
    ]
}

/// What somebody who only watches knows of the site.
#[derive(Debug, Default)]
struct Watcher {
    /// A version was published in the store.
    has_files: bool,
    /// Somebody took it down, and nobody has put it up or published it since.
    taken_down: bool,
}

impl Watcher {
    fn sees(&mut self, event: Event) {
        match event {
            Event::FinishPublish => self.has_files = true,
            Event::TakeDown => self.taken_down = true,
            Event::PutUp | Event::BeginPublish { .. } => self.taken_down = false,
            // Somebody stopped the first publish, which failed then. The site is a draft, and a draft is not offline.
            Event::BeginReplace { .. } if !self.has_files => self.taken_down = false,
            _ => {}
        }
    }
}

proptest! {
    /// The clocks go anywhere, as they do when somebody sets them.
    #[test]
    fn no_sequence_of_events_breaks_a_life(
        events in prop::collection::vec((event(), time(), time()), 0..60)
    ) {
        let mut life = Life::NEW;
        let mut watcher = Watcher::default();
        for (event, now, grace) in events {
            let at = Moment { now, grace };
            let before = life;
            if let Ok(after) = life.after(event, at) {
                watcher.sees(event);
                life = after;
            }
            // Nobody sees a site without files, or one that somebody took down.
            prop_assert!(!life.is_served() || watcher.has_files);
            prop_assert!(!life.is_served() || !watcher.taken_down);
            prop_assert_eq!(life.is_served(), life.state == SiteState::Published);
            // A site that is not there yet stays a draft, and never is one again.
            prop_assert_eq!(life.state == SiteState::Draft, !watcher.has_files);
            // The name is kept from the next owner for as long as there can be files.
            let publishing = matches!(life.version, Some(Version::Publishing { .. }));
            prop_assert_eq!(life.leaves().site, watcher.has_files || publishing);
            prop_assert_eq!(life.leaves().draft, life.version.is_some());
            // The grace counts for sites that are offline, and for every expired one.
            if life.state == SiteState::Expired {
                prop_assert!(life.grace_from.is_some() && life.expires_at.is_some());
            }
            if life.grace_from.is_some() {
                prop_assert!(matches!(life.state, SiteState::Expired | SiteState::Unpublished));
            }
            if life.grace_from.is_some() {
                prop_assert!(life.expires_at.is_some());
            }
            // Only a whole archive is published.
            if matches!(life.version, Some(Version::Publishing { .. })) {
                prop_assert_ne!(before.version, Some(Version::Filling));
            }
            // Until a version is published, nothing about it changes the site. A grace can start anew.
            if let Event::StartVersion | Event::StartFilling | Event::FinishFilling | Event::FailFilling | Event::DropVersion | Event::BeginPublish { .. } | Event::BeginReplace { .. } | Event::FailPublish = event {
                prop_assert_eq!((life.state, life.expires_at), (before.state, before.expires_at));
                prop_assert_eq!(life.grace_from.is_some(), before.grace_from.is_some());
            }
            // Only an end that has come takes a site offline without somebody.
            if before.is_served() && !life.is_served() && event != Event::TakeDown {
                // The end it has now: a version that is finished late brings its own.
                prop_assert!(life.expires_at.is_some_and(|end| end <= now));
                prop_assert!(life.expires_at == before.expires_at || event == Event::FinishPublish);
            }
            // After a look at the clock nothing is served that is over, and a second look changes nothing.
            let ticked = life.after(Event::Tick, at).unwrap();
            prop_assert!(!ticked.is_served() || ticked.expires_at.is_none_or(|end| end > now));
            prop_assert_eq!(ticked.after(Event::Tick, at), Ok(ticked));
            prop_assert_eq!(ticked.version, life.version);
        }
    }

    #[test]
    fn whoever_asks_twice_gets_the_same(
        events in prop::collection::vec((event(), time()), 0..30), now in time(), end in end()
    ) {
        let mut life = Life::NEW;
        for (event, now) in events {
            life = life.after(event, Moment { now, grace: 0 }).unwrap_or(life);
        }
        let at = Moment { now, grace: 1 };
        for event in [Event::TakeDown, Event::PutUp, Event::SetEnd(end), Event::Tick] {
            if let Ok(once) = life.after(event, at) {
                prop_assert_eq!(once.after(event, at), Ok(once));
            }
        }
    }

    /// The clock is read every minute. Some of the readings are wrong, by anything.
    #[test]
    fn a_wrong_reading_costs_an_hour_at_most(
        wrong in prop::collection::btree_map(1..500_i64, any::<i64>(), 0..5)
    ) {
        const MINUTE: i64 = 60_000;
        const START: i64 = 1_800_000_000_000;
        let mut clock = GraceClock::default().read(START);
        let mut right = START;
        for step in 1..=500_i64 {
            right = START.saturating_add(MINUTE.saturating_mul(step));
            let before = clock;
            clock = clock.read(wrong.get(&step).copied().unwrap_or(right));
            prop_assert!(clock.shows >= before.shows);
            prop_assert!(clock.shows.saturating_sub(before.shows) <= MAX_GRACE_STEP_MS);
        }
        let wrong = i64::try_from(wrong.len()).unwrap();
        let passed = right.saturating_sub(START);
        // A wrong reading spoils the step to it and the one after it.
        prop_assert!(clock.shows >= passed.saturating_sub(wrong.saturating_mul(2 * MINUTE)));
        prop_assert!(clock.shows <= passed.saturating_add(wrong.saturating_mul(MAX_GRACE_STEP_MS)));
    }
}
