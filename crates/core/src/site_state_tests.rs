//! Tests of [`crate::site_state`]. The sequences of events are in `tests/site_state_properties.rs`.

use super::*;

const NOW: i64 = 1_800_000_000_000;
const AT: Moment = Moment {
    now: NOW,
    grace: 500,
};
const ONLINE: Version = publishing(true, None);
const OFFLINE: Version = publishing(false, None);

const fn publishing(goes_online: bool, end: Option<End>) -> Version {
    Version::Publishing { goes_online, end }
}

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
        (
            Refusal::Text,
            "the site is a text: it takes no files, and is replaced as a whole at its address with /text; /text/to-files makes it a site with files",
        ),
        (
            Refusal::Files,
            "the site has files of its own: a text takes their place only with replace_files=true, and they are gone then",
        ),
        (Refusal::NoText, "the site is not a text"),
        (
            Refusal::HasKey,
            "the site was made without an account: whoever has its key changes it, and it has no edit link",
        ),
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
        // The site stays as it is, with the end it had. Only a grace that has begun starts anew.
        let grace_from = life.grace_from.map(|_before| AT.grace);
        for end in [End::Never, End::At(NOW + 1)] {
            assert_eq!(
                begin(draft, Some(end)),
                Ok(Life {
                    grace_from,
                    version: Some(publishing(true, Some(end))),
                    ..life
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

/// ADR 0067: only somebody puts a site up that was taken offline, not a new content.
#[test]
fn a_replacement_leaves_a_site_offline() {
    let ends = [None, Some(End::Never), Some(End::At(NOW + 1))];
    for life in ALL {
        let draft = with(life, Version::Draft);
        for end in ends {
            let publish = draft.after(Event::BeginPublish { end }, AT);
            let replace = draft.after(Event::BeginReplace { end }, AT);
            if life.state == SiteState::Unpublished {
                assert_eq!(
                    replace,
                    publish.map(|begun| with(begun, publishing(false, end)))
                );
            } else {
                assert_eq!(replace, publish);
            }
        }
        for version in [None, Some(ONLINE)] {
            let life = Life { version, ..life };
            let end = Some(End::Never);
            assert_eq!(
                life.after(Event::BeginReplace { end }, AT),
                life.after(Event::BeginPublish { end }, AT)
            );
        }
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

/// The end that was chosen with the version comes with it, whatever end the site had.
#[test]
fn a_finished_publish_brings_its_end() {
    for before in ALL {
        for (goes_online, state) in [
            (true, SiteState::Published),
            (false, SiteState::Unpublished),
        ] {
            for end in [End::Never, End::At(NOW + 1)] {
                assert_eq!(
                    with(before, publishing(goes_online, Some(end)))
                        .after(Event::FinishPublish, AT),
                    Ok(life(state, end.millis(), None))
                );
            }
        }
        // It has passed since.
        let late = with(before, publishing(true, Some(End::At(NOW))));
        assert_eq!(
            late.after(Event::FinishPublish, AT),
            Ok(life(SiteState::Expired, Some(NOW), Some(AT.grace)))
        );
    }
}

/// Found by `no_sequence_of_events_breaks_a_life`: the new end was the end of the site from the begin on, so an expired
/// site had none, or one in the future, while its grace ran. After a failed publish it was deleted all the same.
#[test]
fn a_publish_of_an_expired_site_changes_its_end_only_when_it_is_finished() {
    for end in [End::Never, End::At(NOW + 1)] {
        let begun = with(EXPIRED, Version::Draft)
            .after(Event::BeginPublish { end: Some(end) }, AT)
            .unwrap();
        assert_eq!(
            (begun.state, begun.expires_at, begun.grace_from),
            (SiteState::Expired, EXPIRED.expires_at, Some(AT.grace))
        );
        let failed = begun.after(Event::FailPublish, AT).unwrap();
        assert_eq!(failed.expires_at, EXPIRED.expires_at);
        assert_eq!(
            begun.after(Event::FinishPublish, AT),
            Ok(life(SiteState::Published, end.millis(), None))
        );
    }
}

/// Every step of somebody while a version with an end of its own is published.
#[test]
fn the_end_of_a_version_survives_all_but_a_newer_one() {
    let own = Some(End::At(NOW + 9));
    let (up, down) = (publishing(true, own), publishing(false, own));
    let after = |life: Life, event| life.after(event, AT);
    assert_eq!(
        after(with(PUBLISHED, up), Event::TakeDown),
        Ok(with(UNPUBLISHED, down))
    );
    assert_eq!(
        after(with(UNPUBLISHED, down), Event::PutUp),
        Ok(with(PUBLISHED, up))
    );
    for (before, version, state) in [
        (PUBLISHED, up, SiteState::Published),
        (UNPUBLISHED, down, SiteState::Unpublished),
        (EXPIRED, up, SiteState::Published),
    ] {
        let goes_online = version == up;
        assert_eq!(
            after(with(before, version), Event::SetEnd(End::Never)),
            Ok(with(life(state, None, None), publishing(goes_online, None)))
        );
    }
    assert_eq!(
        after(with(PUBLISHED, Version::Draft), Event::SetEnd(End::Never)),
        Ok(with(PERMANENT, Version::Draft))
    );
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

#[test]
fn an_archive_fills_a_version_as_a_whole_or_not_at_all() {
    let at = Moment { now: 0, grace: 0 };
    let filling = Life::NEW.after(Event::StartFilling, at).unwrap();
    assert_eq!(filling.version, Some(Version::Filling));
    assert!(filling.leaves().draft);
    let end = Some(End::Never);
    assert_eq!(
        filling.after(Event::BeginPublish { end }, at),
        Err(Refusal::Filling)
    );
    for start in [Event::StartVersion, Event::StartFilling] {
        assert_eq!(filling.after(start, at), Err(Refusal::VersionExists));
    }
    for (event, version) in [
        (Event::FinishFilling, Some(Version::Draft)),
        (Event::FailFilling, None),
        (Event::DropVersion, None),
    ] {
        let after = Life { version, ..filling };
        assert_eq!(filling.after(event, at), Ok(after));
    }
    // Neither says anything about a version that is not filled.
    let draft = Life::NEW.after(Event::StartVersion, at).unwrap();
    let publishing = draft.after(Event::BeginPublish { end }, at).unwrap();
    for life in [Life::NEW, draft, publishing] {
        for event in [Event::FinishFilling, Event::FailFilling] {
            assert_eq!(life.after(event, at), Err(Refusal::NoVersion));
        }
    }
    // The site goes its way meanwhile.
    let online = Life {
        state: SiteState::Published,
        ..filling
    };
    for event in [Event::TakeDown, Event::PutUp, Event::SetEnd(End::At(9))] {
        let version = online.after(event, at).unwrap().version;
        assert_eq!(version, Some(Version::Filling), "{event:?}");
    }
}
