//! Tests of [`crate::site_state`]. The sequences of events are in `tests/site_state_properties.rs`.

use super::*;

const NOW: i64 = 1_800_000_000_000;
const AT: Moment = Moment {
    now: NOW,
    grace: 500,
};
const ONLINE: Version = Version::Publishing { goes_online: true };
const OFFLINE: Version = Version::Publishing { goes_online: false };

const fn life(state: SiteState, expires_at: Option<i64>, grace_from: Option<i64>) -> Life {
    Life {
        state,
        expires_at,
        grace_from,
        version: None,
    }
}

const fn with(life: Life, version: Version) -> Life {
    Life {
        version: Some(version),
        ..life
    }
}

const LATER: Option<i64> = Some(NOW + 1);
const DRAFT: Life = Life::NEW;
const PUBLISHED: Life = life(SiteState::Published, LATER, None);
const PERMANENT: Life = life(SiteState::Published, None, None);
const UNPUBLISHED: Life = life(SiteState::Unpublished, LATER, None);
const EXPIRED: Life = life(SiteState::Expired, Some(NOW), Some(100));
/// Taken offline, and over since.
const OVER: Life = life(SiteState::Unpublished, Some(NOW), Some(100));
const ALL: [Life; 6] = [DRAFT, PUBLISHED, PERMANENT, UNPUBLISHED, EXPIRED, OVER];

#[test]
fn the_names() {
    for (state, name) in [
        (SiteState::Draft, "draft"),
        (SiteState::Published, "published"),
        (SiteState::Expired, "expired"),
        (SiteState::Unpublished, "unpublished"),
    ] {
        assert_eq!(state.as_str(), name);
        assert_eq!(SiteState::parse(name), Ok(state));
    }
    assert_eq!(SiteState::ALL.len(), 4);
    assert_eq!(
        SiteState::parse("deleted"),
        Err(UnknownName("deleted".to_owned()))
    );
    for (refusal, text) in [
        (Refusal::VersionExists, "the site has a new version already"),
        (Refusal::NoVersion, "the site has no new version"),
        (Refusal::Publishing, "the new version is being published"),
        (Refusal::NotPublishing, "no publish of the site has begun"),
        (Refusal::NeverPublished, "the site was never published"),
        (Refusal::NeedsEnd, "the site needs a new end"),
        (Refusal::EndPassed, "the new end is not in the future"),
    ] {
        assert_eq!(refusal.to_string(), text);
    }
}

#[test]
fn only_a_published_site_is_served() {
    for life in ALL {
        let served = life == PUBLISHED || life == PERMANENT;
        for version in [None, Some(Version::Draft), Some(ONLINE), Some(OFFLINE)] {
            let life = Life { version, ..life };
            assert_eq!(life.is_served(), served, "{life:?}");
        }
    }
}

#[test]
fn a_deletion_knows_which_files_there_can_be() {
    let leaves = |site, draft| Leaves { site, draft };
    assert_eq!(DRAFT.leaves(), leaves(false, false));
    assert_eq!(with(DRAFT, Version::Draft).leaves(), leaves(false, true));
    // The store may have published it already.
    assert_eq!(with(DRAFT, ONLINE).leaves(), leaves(true, true));
    assert_eq!(with(DRAFT, OFFLINE).leaves(), leaves(true, true));
    for life in &ALL[1..] {
        assert_eq!(life.leaves(), leaves(true, false));
        assert_eq!(with(*life, Version::Draft).leaves(), leaves(true, true));
    }
}

#[test]
fn a_version_is_started_once_and_dropped_while_it_is_a_draft() {
    for life in ALL {
        let draft = with(life, Version::Draft);
        assert_eq!(life.after(Event::StartVersion, AT), Ok(draft));
        assert_eq!(draft.after(Event::DropVersion, AT), Ok(life));
        assert_eq!(life.after(Event::DropVersion, AT), Err(Refusal::NoVersion));
        for version in [Version::Draft, ONLINE, OFFLINE] {
            assert_eq!(
                with(life, version).after(Event::StartVersion, AT),
                Err(Refusal::VersionExists)
            );
        }
        for version in [ONLINE, OFFLINE] {
            assert_eq!(
                with(life, version).after(Event::DropVersion, AT),
                Err(Refusal::Publishing)
            );
            assert_eq!(with(life, version).after(Event::FailPublish, AT), Ok(draft));
        }
        for life in [life, draft] {
            for event in [Event::FailPublish, Event::FinishPublish] {
                assert_eq!(life.after(event, AT), Err(Refusal::NotPublishing));
            }
        }
    }
}

#[test]
fn a_publish_begins_with_an_end() {
    let begin = |life: Life, end| life.after(Event::BeginPublish { end }, AT);
    for life in ALL {
        for end in [None, Some(End::Never)] {
            assert_eq!(begin(life, end), Err(Refusal::NoVersion));
            assert_eq!(begin(with(life, ONLINE), end), Err(Refusal::Publishing));
        }
        let draft = with(life, Version::Draft);
        for passed in [NOW - 1, NOW] {
            assert_eq!(begin(draft, Some(End::At(passed))), Err(Refusal::EndPassed));
        }
        // The grace of an expired site starts anew, the other sites are not over any more.
        let grace_from = (life == EXPIRED).then_some(AT.grace);
        for end in [End::Never, End::At(NOW + 1)] {
            assert_eq!(
                begin(draft, Some(end)),
                Ok(Life {
                    state: life.state,
                    expires_at: end.millis(),
                    grace_from,
                    version: Some(ONLINE),
                })
            );
        }
    }
    for life in [PUBLISHED, PERMANENT, UNPUBLISHED] {
        assert_eq!(
            begin(with(life, Version::Draft), None),
            Ok(with(life, ONLINE))
        );
    }
    // Over, but nobody looked at the clock yet.
    let just_over = life(SiteState::Published, Some(NOW), None);
    for life in [DRAFT, EXPIRED, OVER, just_over] {
        assert_eq!(
            begin(with(life, Version::Draft), None),
            Err(Refusal::NeedsEnd)
        );
    }
}

#[test]
fn a_finished_publish_puts_the_site_up() {
    let finish = |life: Life, version| with(life, version).after(Event::FinishPublish, AT);
    for state in SiteState::ALL {
        let grace_from = (state == SiteState::Expired).then_some(100);
        for expires_at in [None, LATER] {
            let before = life(state, expires_at, grace_from);
            assert_eq!(
                finish(before, ONLINE),
                Ok(life(SiteState::Published, expires_at, None))
            );
            // Somebody took it down while the store published it.
            assert_eq!(
                finish(before, OFFLINE),
                Ok(life(SiteState::Unpublished, expires_at, None))
            );
        }
        // The end came while the publish was cut off.
        let before = life(state, Some(NOW), grace_from);
        let over = |state| Ok(life(state, Some(NOW), Some(AT.grace)));
        assert_eq!(finish(before, ONLINE), over(SiteState::Expired));
        assert_eq!(finish(before, OFFLINE), over(SiteState::Unpublished));
    }
}

#[test]
fn whoever_takes_a_site_down_keeps_it_down() {
    let down = |life: Life| life.after(Event::TakeDown, AT);
    assert_eq!(down(DRAFT), Err(Refusal::NeverPublished));
    assert_eq!(
        down(with(DRAFT, Version::Draft)),
        Err(Refusal::NeverPublished)
    );
    for version in [ONLINE, OFFLINE] {
        assert_eq!(down(with(DRAFT, version)), Ok(with(DRAFT, OFFLINE)));
        assert_eq!(
            down(with(PUBLISHED, version)),
            Ok(with(UNPUBLISHED, OFFLINE))
        );
    }
    assert_eq!(down(PUBLISHED), Ok(UNPUBLISHED));
    assert_eq!(
        down(with(PUBLISHED, Version::Draft)),
        Ok(with(UNPUBLISHED, Version::Draft))
    );
    assert_eq!(down(UNPUBLISHED), Ok(UNPUBLISHED));
    // The grace goes on, and a new end does not bring it back any more.
    assert_eq!(down(EXPIRED), Ok(OVER));
    assert_eq!(
        OVER.after(Event::SetEnd(End::At(NOW + 1)), AT),
        Ok(UNPUBLISHED)
    );
}

#[test]
fn a_site_that_is_down_is_put_up_again() {
    let up = |life: Life| life.after(Event::PutUp, AT);
    for version in [None, Some(Version::Draft)] {
        let of = |life| Life { version, ..life };
        assert_eq!(up(of(UNPUBLISHED)), Ok(of(PUBLISHED)));
        assert_eq!(up(of(PUBLISHED)), Ok(of(PUBLISHED)));
        assert_eq!(up(of(DRAFT)), Err(Refusal::NeverPublished));
        for life in [EXPIRED, OVER] {
            assert_eq!(up(of(life)), Err(Refusal::NeedsEnd));
        }
    }
    assert_eq!(up(with(DRAFT, OFFLINE)), Err(Refusal::NeverPublished));
    assert_eq!(up(with(UNPUBLISHED, OFFLINE)), Ok(with(PUBLISHED, ONLINE)));
    let just_over = life(SiteState::Unpublished, Some(NOW), None);
    assert_eq!(up(just_over), Err(Refusal::NeedsEnd));
}

#[test]
fn a_new_end_brings_an_expired_site_back() {
    let set = |life: Life, end| life.after(Event::SetEnd(end), AT);
    for end in [End::Never, End::At(NOW + 1)] {
        let of = |state| Ok(life(state, end.millis(), None));
        assert_eq!(set(PUBLISHED, end), of(SiteState::Published));
        assert_eq!(set(EXPIRED, end), of(SiteState::Published));
        assert_eq!(set(UNPUBLISHED, end), of(SiteState::Unpublished));
        assert_eq!(set(OVER, end), of(SiteState::Unpublished));
        assert_eq!(set(DRAFT, end), Err(Refusal::NeverPublished));
    }
    for life in &ALL[1..] {
        for passed in [NOW - 1, NOW] {
            assert_eq!(set(*life, End::At(passed)), Err(Refusal::EndPassed));
        }
    }
}

#[test]
fn the_clock_ends_a_site_once() {
    let tick = |life: Life| life.after(Event::Tick, AT).unwrap();
    for life in ALL {
        assert_eq!(tick(life), life);
    }
    for expires_at in [Some(NOW), Some(NOW - 1)] {
        assert_eq!(
            tick(life(SiteState::Published, expires_at, None)),
            life(SiteState::Expired, expires_at, Some(AT.grace))
        );
        assert_eq!(
            tick(life(SiteState::Unpublished, expires_at, None)),
            life(SiteState::Unpublished, expires_at, Some(AT.grace))
        );
        // Its publish has not come to an end.
        let draft = with(life(SiteState::Draft, expires_at, None), ONLINE);
        assert_eq!(tick(draft), draft);
    }
}

#[test]
fn the_grace_is_over_after_its_time() {
    for (grace, over) in [
        (99, false),
        (100, false),
        (149, false),
        (150, true),
        (151, true),
    ] {
        assert_eq!(EXPIRED.grace_is_over(grace, 50), over, "{grace}");
    }
    assert!(!PUBLISHED.grace_is_over(i64::MAX, 1));
}

#[test]
fn the_grace_clock_goes_forward_in_small_steps() {
    let hour = 3_600_000;
    assert_eq!(MAX_GRACE_STEP_MS, hour);
    let first = GraceClock::default().read(NOW);
    let clock = |shows, read_at| GraceClock {
        shows,
        read_at: Some(read_at),
    };
    assert_eq!(first, clock(0, NOW));
    let next = first.read(NOW + 60_000);
    assert_eq!(next, clock(60_000, NOW + 60_000));
    assert_eq!(first.read(NOW + hour - 1).shows, hour - 1);
    assert_eq!(first.read(NOW + hour).shows, hour);
    assert_eq!(first.read(NOW + hour + 1).shows, hour);
    // A year ahead for one reading, and right again.
    let ahead = next.read(NOW + 8760 * hour);
    assert_eq!(ahead.shows, 60_000 + hour);
    let right = ahead.read(NOW + 120_000);
    assert_eq!(right, clock(60_000 + hour, NOW + 120_000));
    // In 1970 for one reading, and right again.
    let behind = next.read(0);
    assert_eq!(behind, clock(60_000, 0));
    assert_eq!(behind.read(NOW), clock(60_000 + hour, NOW));
    assert_eq!(clock(5, i64::MIN).read(i64::MAX).shows, 5 + hour);
}
