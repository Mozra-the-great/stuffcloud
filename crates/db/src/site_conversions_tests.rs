//! Tests of [`crate::site_conversions`].

use stuffcloud_core::etag::Condition;
use stuffcloud_core::site_state::Version;
use stuffcloud_core::token::Token;

use super::*;
use crate::site_texts::NewText;
use crate::site_texts::tests::{
    ANYTHING, LIFETIME, NOW, PLAIN, Scene, USAGE, ctx, done, draft, dry, record, stopped,
};
use crate::{ActingLink, UploadRequest, UploadRoom, token_hash};

/// What the raw files alone use.
const RAW: SiteUsage = SiteUsage {
    bytes: 1000,
    files: 2,
    folders: 0,
};

impl Scene {
    fn to_files_if(
        &self,
        site: i64,
        (number, etag): (i64, &str),
        (preconditions, owner): (&Preconditions, &SiteOwner<'_>),
        ctx: &WriteContext,
    ) -> TextStart {
        let draft = draft(number);
        let new = ToFiles {
            site,
            preconditions,
            etag,
            draft: &draft,
            usage: RAW,
        };
        self.db.start_to_files(&new, owner, ctx).unwrap()
    }

    fn to_files(&self, site: i64, (number, etag): (i64, &str), ctx: &WriteContext) -> TextStart {
        self.to_files_if(site, (number, etag), (&ANYTHING, &self.alice), ctx)
    }

    fn begin_files(&self, site: i64, number: i64, now: i64) -> SiteStep {
        self.db
            .begin_to_files(site, &draft(number), &self.alice, &ctx(now))
            .unwrap()
    }

    fn to_text(
        &self,
        site: i64,
        number: i64,
        preconditions: &Preconditions,
        ctx: &WriteContext,
    ) -> TextStart {
        let new = NewText {
            site,
            preconditions,
            draft: &draft(number),
            record: &record("back"),
            page: PLAIN,
            usage: USAGE,
            lifetime: None,
            replaces_files: true,
        };
        self.db.start_text(&new, &self.alice, ctx).unwrap()
    }

    fn link(&self, site: i64) -> ActingLink {
        let hash = token_hash(&Token::from_bytes([7; 32]));
        let _site = done(
            self.db
                .set_edit_link(site, &hash, Whose::Everybody, &ctx(NOW)),
        );
        ActingLink {
            site,
            token_hash: hash,
        }
    }

    fn opens(&self, link: &ActingLink) -> bool {
        let open = self.db.find_edit_link(&link.token_hash, NOW + 9).unwrap();
        open.is_some()
    }

    fn actions(&self, from: usize) -> Vec<String> {
        let rows = self.audit().split_off(from);
        rows.into_iter().map(|(action, _actor)| action).collect()
    }

    /// The whole way of a text to files.
    fn converted(&self, site: i64, (number, etag): (i64, &str)) -> Site {
        let started = self.to_files(site, (number, etag), &ctx(NOW));
        assert!(matches!(started, TextStart::Started(..)), "{started:?}");
        let _begun = done(Ok(self.begin_files(site, number, NOW)));
        self.finish(site, number, NOW + 1)
    }
}

#[test]
fn a_text_stays_one_until_its_files_are_published() {
    let scene = Scene::new();
    let id = scene.new_site("garden");
    let _site = scene.text(id, (1, "one"), NOW);
    let link = scene.link(id);
    let before = scene.site(id);
    let rows = scene.audit().len();

    let TextStart::Started(change, shown) = scene.to_files(id, (2, "one"), &dry(NOW)) else {
        panic!("refused");
    };
    assert_eq!(change, Change::Updated);
    assert_eq!((shown.text, shown.edit_link_at), (None, None));
    assert_eq!((shown.version, shown.usage), (None, RAW));
    assert_eq!(scene.site(id), before);

    let TextStart::Started(_change, started) = scene.to_files(id, (2, "one"), &ctx(NOW)) else {
        panic!("refused");
    };
    assert_eq!(
        (&started.text, started.edit_link_at),
        (&before.text, before.edit_link_at)
    );
    let version = started.version.clone().unwrap();
    assert_eq!(
        (version.stage, version.usage, &version.text),
        (Version::Filling, RAW, &None)
    );
    assert!(started.has_whole_version());
    let used = scene.db.hosting_usage(scene.alice.user_id()).unwrap();
    assert_eq!(used.usage.bytes, before.usage.bytes + RAW.bytes);

    let begun = done(Ok(scene.begin_files(id, 2, NOW)));
    assert!(matches!(
        begun.version.as_ref().unwrap().stage,
        Version::Publishing {
            goes_online: true,
            end: None
        }
    ));
    assert!(begun.text.is_some() && scene.opens(&link));
    assert_eq!(scene.actions(rows), [""; 0], "nothing has happened yet");

    let site = scene.finish(id, 2, NOW + 1);
    assert_eq!(
        (&site.text, site.edit_link_at, &site.version),
        (&None, None, &None)
    );
    assert_eq!(
        (site.state, site.expires_at),
        (SiteState::Published, Some(NOW + LIFETIME))
    );
    assert!(!site.has_whole_version() && !scene.opens(&link));
    assert_eq!(
        scene.actions(rows),
        [
            "site.edit_link_removed",
            SITE_TEXT_TO_FILES,
            "site.published"
        ]
    );
    // With whoever began it, though the app finished it by itself.
    for (_action, actor) in scene.audit().split_off(rows) {
        assert_eq!(actor.as_deref(), Some("user:1/session"));
    }
}

#[test]
fn a_text_without_a_link_leaves_no_word_of_one() {
    let scene = Scene::new();
    let id = scene.new_site("garden");
    let _site = scene.text(id, (1, "one"), NOW);
    let rows = scene.audit().len();
    let _site = scene.converted(id, (2, "one"));
    assert_eq!(scene.actions(rows), [SITE_TEXT_TO_FILES, "site.published"]);
}

#[test]
fn files_become_a_text_only_when_that_is_asked_for_and_the_old_link_stays_dead() {
    let scene = Scene::new();
    let id = scene.new_site("garden");
    let _site = scene.text(id, (1, "one"), NOW);
    let link = scene.link(id);
    let files = scene.converted(id, (2, "one"));
    assert_eq!(
        scene.start(id, (3, "two"), None, &ctx(NOW)),
        stopped(Refusal::Files)
    );

    // There is no text yet, so the condition is about the site.
    let when = |etag: &str| Preconditions {
        if_match: Some(Condition::Tags(vec![EntityTag::strong(etag).unwrap()])),
        if_none_match: None,
    };
    let failed = TextStart::Stopped(SiteStep::PreconditionFailed);
    assert_eq!(scene.to_text(id, 3, &when("one"), &ctx(NOW)), failed);
    let rows = scene.audit().len();
    let same = when(&files.etag());
    let TextStart::Started(change, shown) = scene.to_text(id, 3, &same, &dry(NOW)) else {
        panic!("refused");
    };
    assert_eq!(change, Change::Created);
    assert_eq!(shown.text.unwrap().record, record("back"));
    assert_eq!(scene.site(id), files);
    assert_eq!(scene.actions(rows), [""; 0]);

    let started = scene.to_text(id, 3, &same, &ctx(NOW));
    assert!(matches!(started, TextStart::Started(Change::Created, _)));
    let _begun = done(
        scene
            .db
            .begin_text(id, &draft(3), None, &scene.alice, &ctx(NOW)),
    );
    assert_eq!(scene.site(id).text, None);
    let site = scene.finish(id, 3, NOW + 2);
    assert_eq!(site.text.unwrap().record, record("back"));
    assert_eq!(site.edit_link_at, None);
    assert!(!scene.opens(&link));
    assert_eq!(scene.actions(rows), [SITE_FILES_TO_TEXT, "site.published"]);
    // From now on it is the tag of the text again.
    let next = scene.to_text(id, 4, &when("back"), &ctx(NOW));
    assert!(matches!(next, TextStart::Unchanged(_)), "{next:?}");
}

/// `If-None-Match: *` is "only if the site has no text yet", whatever else it has.
#[test]
fn a_site_with_files_has_no_text_yet() {
    let scene = Scene::new();
    let id = scene.new_site("garden");
    let _site = scene.text(id, (1, "one"), NOW);
    let first = |if_match: Option<&str>| Preconditions {
        if_match: if_match.map(|etag| Condition::Tags(vec![EntityTag::strong(etag).unwrap()])),
        if_none_match: Some(Condition::Any),
    };
    let failed = TextStart::Stopped(SiteStep::PreconditionFailed);
    assert_eq!(scene.to_text(id, 2, &first(None), &dry(NOW)), failed);

    let files = scene.converted(id, (2, "one"));
    // Both headers count, each for its own.
    assert_eq!(scene.to_text(id, 3, &first(Some("one")), &dry(NOW)), failed);
    for when in [first(None), first(Some(&files.etag()))] {
        let started = scene.to_text(id, 3, &when, &dry(NOW));
        assert!(
            matches!(started, TextStart::Started(Change::Created, _)),
            "{started:?}"
        );
    }
}

/// The owner makes a link while the files are being published: it is one for the text, so it goes with it.
#[test]
fn a_link_that_is_made_during_the_publish_ends_with_the_text() {
    let scene = Scene::new();
    let id = scene.new_site("garden");
    let _site = scene.text(id, (1, "one"), NOW);
    let _started = scene.to_files(id, (2, "one"), &ctx(NOW));
    let _begun = done(Ok(scene.begin_files(id, 2, NOW)));
    let link = scene.link(id);
    assert!(scene.opens(&link));
    let rows = scene.audit().len();
    let site = scene.finish(id, 2, NOW + 1);
    assert_eq!((site.text, site.edit_link_at), (None, None));
    assert!(!scene.opens(&link));
    assert_eq!(
        scene.actions(rows),
        [
            "site.edit_link_removed",
            SITE_TEXT_TO_FILES,
            "site.published"
        ]
    );
    // The row is gone, so no later text brings it back.
    let _started = scene.to_text(id, 3, &ANYTHING, &ctx(NOW));
    let _begun = done(
        scene
            .db
            .begin_text(id, &draft(3), None, &scene.alice, &ctx(NOW)),
    );
    assert_eq!(scene.finish(id, 3, NOW + 2).edit_link_at, None);
    assert!(!scene.opens(&link));
}

/// The first text of a site and another text take the place of no files.
#[test]
fn a_text_that_replaces_no_files_does_not_say_so() {
    let scene = Scene::new();
    let id = scene.new_site("garden");
    for number in [1, 2] {
        let rows = scene.audit().len();
        let etag = format!("text {number}");
        let new = NewText {
            site: id,
            preconditions: &ANYTHING,
            draft: &draft(number),
            record: &record(&etag),
            page: PLAIN,
            usage: USAGE,
            lifetime: None,
            replaces_files: true,
        };
        let _started = scene.db.start_text(&new, &scene.alice, &ctx(NOW)).unwrap();
        let _begun = done(
            scene
                .db
                .begin_text(id, &draft(number), None, &scene.alice, &ctx(NOW)),
        );
        let _site = scene.finish(id, number, NOW);
        assert_eq!(scene.actions(rows), ["site.published"]);
    }
}

#[test]
fn what_cannot_become_files_is_refused_before_anything_is_noted() {
    let scene = Scene::new();
    let id = scene.new_site("garden");
    assert_eq!(
        scene.to_files(id, (2, "one"), &ctx(NOW)),
        stopped(Refusal::NoText)
    );
    let _site = scene.text(id, (1, "one"), NOW);
    let not_there = TextStart::Stopped(SiteStep::NotFound);
    assert_eq!(scene.to_files(id + 1, (2, "one"), &ctx(NOW)), not_there);
    let bob = scene.to_files_if(id, (2, "one"), (&ANYTHING, &scene.bob), &ctx(NOW));
    assert_eq!(bob, not_there);

    // Another text than the one that was read, or than the one the caller means.
    let failed = TextStart::Stopped(SiteStep::PreconditionFailed);
    assert_eq!(scene.to_files(id, (2, "two"), &ctx(NOW)), failed);
    let other = Preconditions {
        if_match: Some(Condition::Tags(vec![EntityTag::strong("two").unwrap()])),
        if_none_match: None,
    };
    let refused = scene.to_files_if(id, (2, "one"), (&other, &scene.alice), &ctx(NOW));
    assert_eq!(refused, failed);

    // One that is over needs an end first.
    let over = scene.to_files(id, (2, "one"), &ctx(NOW + LIFETIME));
    assert_eq!(over, stopped(Refusal::NeedsEnd));
    scene.zone(false);
    let denied = scene.to_files(id, (2, "one"), &ctx(NOW));
    assert!(
        matches!(denied, TextStart::Stopped(SiteStep::Denied(_))),
        "{denied:?}"
    );
    scene.zone(true);
    assert_eq!(scene.site(id).version, None);

    let _started = scene.to_files(id, (2, "one"), &ctx(NOW));
    let twice = scene.to_files(id, (3, "one"), &ctx(NOW));
    assert_eq!(twice, stopped(Refusal::VersionExists));
}

#[test]
fn the_files_count_next_to_the_text_until_they_replace_it() {
    let scene = Scene::new();
    let id = scene.new_site("garden");
    let _site = scene.text(id, (1, "one"), NOW);
    scene.quotas(1);
    let most = 1_000_000;
    let used = scene.site(id).usage.storage();
    let to_files = |bytes| {
        let new = ToFiles {
            site: id,
            preconditions: &ANYTHING,
            etag: "one",
            draft: &draft(2),
            usage: SiteUsage {
                bytes,
                files: 0,
                folders: 0,
            },
        };
        scene
            .db
            .start_to_files(&new, &scene.alice, &dry(NOW))
            .unwrap()
    };
    assert!(matches!(to_files(most - used), TextStart::Started(..)));
    assert_eq!(
        to_files(most - used + 1),
        TextStart::StorageFull { most, used }
    );
}

#[test]
fn nobody_else_gets_at_the_version_of_a_conversion() {
    let scene = Scene::new();
    let id = scene.new_site("garden");
    let _site = scene.text(id, (1, "one"), NOW);
    let _started = scene.to_files(id, (2, "one"), &ctx(NOW));
    let upload = |filling| {
        let version = draft(2);
        let request = UploadRequest {
            site: id,
            draft: &version,
            filling,
            needs: RAW,
            now: NOW,
        };
        scene.db.reserve_upload(&request, &scene.alice).unwrap()
    };
    let publish = |number| {
        let step = scene
            .db
            .begin_publish(id, &draft(number), None, &scene.alice, &ctx(NOW));
        step.unwrap()
    };
    let refused = SiteStep::Refused(Refusal::Text);
    assert_eq!(upload(false), UploadRoom::Refused(Refusal::Text));
    assert_eq!(upload(true), UploadRoom::Refused(Refusal::Text));
    assert_eq!(publish(2), refused);

    // Not even when the store refused the publish and the database failed before it could drop the version.
    let _begun = done(Ok(scene.begin_files(id, 2, NOW)));
    let failed = done(scene.db.fail_publish(id, &draft(2), &ctx(NOW)));
    assert_eq!(failed.version.unwrap().stage, Version::Draft);
    assert_eq!(upload(false), UploadRoom::Refused(Refusal::Text));
    assert_eq!(publish(2), refused);
    // Such a one is not begun again either.
    assert!(matches!(
        scene.begin_files(id, 2, NOW),
        SiteStep::Refused(_)
    ));
}

#[test]
fn what_happens_meanwhile_is_heard() {
    let scene = Scene::new();
    let whose = Whose::Everybody;
    let started = |name: &str| {
        let id = scene.new_site(name);
        let _site = scene.text(id, (id * 10, "one"), NOW);
        let _started = scene.to_files(id, (id * 10 + 1, "one"), &ctx(NOW));
        (id, id * 10 + 1)
    };
    // Its owner takes it offline: it stays so, before and after the publish begins.
    for begun_first in [false, true] {
        let (id, number) = started(if begun_first { "later" } else { "before" });
        if begun_first {
            let _begun = done(Ok(scene.begin_files(id, number, NOW)));
        }
        let _down = done(scene.db.take_site_down(id, whose, &ctx(NOW)));
        if !begun_first {
            let _begun = done(Ok(scene.begin_files(id, number, NOW)));
        }
        let site = scene.finish(id, number, NOW + 1);
        assert_eq!((site.state, site.text), (SiteState::Unpublished, None));
    }
    // Its end comes: it stays the text that it was.
    let (id, number) = started("over");
    let over = scene.begin_files(id, number, NOW + LIFETIME);
    assert_eq!(over, SiteStep::Refused(Refusal::NeedsEnd));
    assert!(scene.site(id).text.is_some());
    // Somebody drops the version, or another one is there.
    let (id, number) = started("dropped");
    let none = SiteStep::Refused(Refusal::NoVersion);
    assert_eq!(scene.begin_files(id, number + 1, NOW), none);
    let _dropped = done(scene.db.drop_version(id, &draft(number), whose, &ctx(NOW)));
    assert_eq!(scene.begin_files(id, number, NOW), none);
    assert!(scene.site(id).text.is_some());
    // The zone is switched off, or the site deleted.
    let (id, number) = started("denied");
    scene.zone(false);
    assert!(matches!(
        scene.begin_files(id, number, NOW),
        SiteStep::Denied(_)
    ));
    scene.zone(true);
    let _gone = scene.db.delete_site(id, whose, &ctx(NOW)).unwrap();
    assert_eq!(scene.begin_files(id, number, NOW), SiteStep::NotFound);
    let (id, number) = started("bobs");
    let bob = scene
        .db
        .begin_to_files(id, &draft(number), &scene.bob, &ctx(NOW));
    assert_eq!(bob.unwrap(), SiteStep::NotFound);
}

/// The version of a text and one that somebody fills are none that this publishes.
#[test]
fn only_the_version_of_a_conversion_begins_here() {
    let scene = Scene::new();
    let id = scene.new_site("garden");
    let _text = scene.start(id, (1, "one"), None, &ctx(NOW));
    let none = SiteStep::Refused(Refusal::NoVersion);
    assert_eq!(scene.begin_files(id, 1, NOW), none);
    let _begun = done(
        scene
            .db
            .begin_text(id, &draft(1), None, &scene.alice, &ctx(NOW)),
    );
    let _site = scene.finish(id, 1, NOW);
    let _text = scene.start(id, (2, "two"), None, &ctx(NOW));
    assert_eq!(scene.begin_files(id, 2, NOW), none);

    let id = scene.new_site("meadow");
    let _filling = done(
        scene
            .db
            .start_filling(id, &draft(3), &scene.alice, &ctx(NOW)),
    );
    assert_eq!(scene.begin_files(id, 3, NOW), none);
}
