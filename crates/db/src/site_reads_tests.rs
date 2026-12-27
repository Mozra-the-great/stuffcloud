//! Tests of [`crate::site_reads`].

use stuffcloud_core::read_once::READ_ID_BYTES;
use stuffcloud_core::site_state::{Refusal, SiteState};
use stuffcloud_core::site_text::{ReadOnce, SavedText};
use stuffcloud_core::token::Token;

use super::*;
use crate::site_life::{SITE_PUBLISHED, SITE_VERSION_STORED};
use crate::site_texts::tests::{
    ANYTHING, HOUR, NEWER, NOW, PLAIN, Scene, USAGE, ctx, done, draft, dry, record, stopped,
};
use crate::sites::{Site, SiteUsage};
use crate::{
    Change, GuardedSite, GuardedText, NewText, SiteStep, TextStart, ToFiles, Traces, Whose, served,
    token_hash,
};

const NOTHING: SiteUsage = SiteUsage {
    bytes: 0,
    files: 0,
    folders: 0,
};

fn id(byte: u8) -> ReadId {
    ReadId::from_bytes([byte; READ_ID_BYTES])
}

fn once(byte: u8, etag: &str) -> TextRecord {
    TextRecord {
        once: Some(id(byte)),
        ..record(etag)
    }
}

/// What the app does by itself.
fn nobody(now: i64) -> WriteContext {
    WriteContext {
        actor: None,
        ..ctx(now)
    }
}

impl Scene {
    fn start_record(
        &self,
        (site, number): (i64, i64),
        record: &TextRecord,
        ctx: &WriteContext,
    ) -> TextStart {
        let new = NewText {
            site,
            preconditions: &ANYTHING,
            draft: &draft(number),
            record,
            page: PLAIN,
            usage: USAGE,
            lifetime: None,
            replaces_files: false,
        };
        self.db.start_text(&new, &self.alice, ctx).unwrap()
    }

    /// Publishes a text that can be read once.
    fn once(&self, (site, number): (i64, i64), record: &TextRecord, now: i64) -> Site {
        let started = self.start_record((site, number), record, &ctx(now));
        assert!(matches!(started, TextStart::Started(..)), "{started:?}");
        let _begun = done(Ok(self.begin(site, number, None, now)));
        self.finish(site, number, now)
    }

    fn read(&self, byte: u8, at: i64, now: i64) -> usize {
        self.db.note_reads(&[(id(byte), at)], &nobody(now)).unwrap()
    }

    fn to_wipe(&self, now: i64) -> Vec<i64> {
        let batch = self.db.texts_to_wipe(now, 0, 9).unwrap();
        assert_eq!(batch.unreadable, Vec::<i64>::new());
        batch.sites.iter().map(|site| site.id).collect()
    }

    fn guarded(&self) -> Vec<GuardedSite> {
        self.db.serving().unwrap().guarded
    }
}

fn text(site: &Site) -> &SavedText {
    site.text.as_ref().unwrap()
}

#[test]
fn a_text_is_unread_until_somebody_reads_it() {
    let scene = Scene::new();
    let site = scene.new_site("garden");
    let published = scene.once((site, 1), &once(7, "one"), NOW);
    assert_eq!(text(&published).once, Some(ReadOnce::Unread(id(7))));
    assert_eq!(scene.db.unread_texts().unwrap(), [id(7)]);
    let guarded = |once| {
        [GuardedSite {
            host: "garden.example.org".to_owned(),
            public: false,
            password: None,
            once: Some(once),
        }]
    };
    assert_eq!(scene.guarded(), guarded(GuardedText::Unread(id(7))));
    assert_eq!(
        scene.db.serving().unwrap().routes["example.org"]
            .iter()
            .collect::<Vec<_>>(),
        ["garden.internal-text-once"]
    );
    assert_eq!(scene.to_wipe(NOW + HOUR), Vec::<i64>::new());
    assert_eq!(scene.db.next_wipe().unwrap(), None);

    // Another text, or the same one a second time, notes nothing.
    assert_eq!(scene.read(8, NOW, NOW + 10), 0);
    let rows = scene.audit().len();
    let before = served();
    assert_eq!(scene.read(7, NOW + 5, NOW + 10), 1);
    assert_ne!(served(), before, "the routes and the file of edge follow");
    assert_eq!(scene.read(7, NOW + 8, NOW + 20), 0);

    let read = scene.site(site);
    let was = text(&published);
    assert_eq!(
        text(&read).once,
        Some(ReadOnce::Read {
            at: NOW + 5,
            presumed: false
        })
    );
    assert_eq!(text(&read).record.title, "");
    assert!(text(&read).record.files.is_empty());
    assert_ne!(text(&read).record.etag, was.record.etag);
    assert_ne!(read.etag(), published.etag());
    assert_eq!((read.usage, read.updated_at), (NOTHING, NOW + 10));
    assert_eq!(read.state, SiteState::Published, "its address stays");
    assert_eq!(scene.audit()[rows..], [(SITE_TEXT_READ.to_owned(), None)]);
    assert_eq!(scene.db.unread_texts().unwrap(), []);
    assert_eq!(scene.guarded(), guarded(GuardedText::Read));
}

#[test]
fn the_time_of_a_mark_is_never_ahead_of_the_clock() {
    let scene = Scene::new();
    let site = scene.new_site("garden");
    for (byte, at, noted) in [(1, NOW + 9, NOW + 3), (2, -5, 0), (3, NOW + 3, NOW + 3)] {
        let _text = scene.once((site, i64::from(byte)), &once(byte, &byte.to_string()), NOW);
        assert_eq!(scene.read(byte, at, NOW + 3), 1);
        let site = scene.site(site);
        assert!(
            matches!(text(&site).once, Some(ReadOnce::Read { at, .. }) if at == noted),
            "{byte}"
        );
    }
}

/// Nothing of the text is left in the database, not even in the free space of its file.
#[test]
fn no_word_of_the_text_stays_in_the_database() {
    let scene = Scene::new();
    let site = scene.new_site("garden");
    let words = ["Xyzzy-title", "xyzzy-name.md", "xyzzy-etag"];
    let mut record = once(7, words[2]);
    words[0].clone_into(&mut record.title);
    words[1].clone_into(&mut record.files[0].name);
    let _text = scene.once((site, 1), &record, NOW);
    // The app is about to write its page again, so there is a second copy.
    let _started = done(
        scene
            .db
            .start_rewrite(site, &draft(2), (&record, NEWER), &USAGE, NOW),
    );
    let found = || {
        let mut found = Vec::new();
        for name in ["texts.sqlite3", "texts.sqlite3-wal"] {
            let bytes = std::fs::read(scene.directory().join(name)).unwrap_or_default();
            for word in words {
                if bytes
                    .windows(word.len())
                    .any(|window| window == word.as_bytes())
                {
                    found.push(word);
                }
            }
        }
        found
    };
    assert_eq!(scene.db.remove_traces(NOW).unwrap(), Traces::Gone);
    assert_ne!(found(), Vec::<&str>::new());
    assert_eq!(scene.read(7, NOW, NOW), 1);
    assert_eq!(scene.db.remove_traces(NOW).unwrap(), Traces::Gone);
    assert_eq!(found(), Vec::<&str>::new());
    // Whoever finds nothing to end leaves nothing to clean, so the file is not rebuilt for it.
    assert_eq!(scene.read(7, NOW, NOW), 0);
    assert_eq!(scene.db.presume_read(&nobody(NOW)).unwrap(), 0);
    assert_eq!(scene.db.remove_traces(NOW).unwrap(), Traces::Gone);
    // A text that only counts as read leaves words behind as well: the next clean-up has something to do.
    let _other = scene.once((scene.new_site("meadow"), 3), &once(8, "other"), NOW);
    assert_eq!(scene.db.presume_read(&nobody(NOW)).unwrap(), 1);
    assert_eq!(scene.db.remove_traces(NOW).unwrap(), Traces::Waiting);
}

#[test]
fn the_files_go_a_moment_after() {
    let scene = Scene::new();
    let site = scene.new_site("garden");
    let _text = scene.once((site, 1), &once(7, "one"), NOW);
    let place = ("example.org".to_owned(), "garden".to_owned());
    let expected = || {
        let expected = scene.db.expected_files().unwrap();
        (expected.sites, expected.leaving_sites)
    };
    assert_eq!(expected(), (vec![place.clone()], vec![]));
    assert!(scene.db.has_site_files().unwrap());
    assert_eq!(scene.read(7, NOW, NOW), 1);
    // A store without them is the right one, and so is one that has them still.
    assert_eq!(expected(), (vec![], vec![place]));
    assert!(!scene.db.has_site_files().unwrap());

    let due = NOW + WIPE_AFTER_MS;
    assert_eq!(scene.db.next_wipe().unwrap(), Some(due));
    assert_eq!(scene.to_wipe(due - 1), Vec::<i64>::new());
    assert_eq!(scene.to_wipe(due), [site]);
    // The clock was ahead when it was noted.
    assert_eq!(scene.to_wipe(NOW), Vec::<i64>::new());
    assert_eq!(scene.to_wipe(NOW - 1), [site]);
    let after = |after, limit| {
        let batch = scene.db.texts_to_wipe(due, after, limit).unwrap();
        batch.sites.len()
    };
    assert_eq!((after(0, 0), after(site, 1), after(site - 1, 1)), (0, 0, 1));

    assert!(!scene.db.note_wiped(site, id(8)).unwrap());
    assert!(!scene.db.note_wiped(site + 1, id(7)).unwrap());
    assert_eq!(scene.to_wipe(due), [site]);
    assert!(scene.db.note_wiped(site, id(7)).unwrap());
    assert!(!scene.db.note_wiped(site, id(7)).unwrap());
    assert_eq!(scene.to_wipe(due), Vec::<i64>::new());
    assert_eq!(expected(), (vec![], vec![]));
    assert_eq!(scene.db.next_wipe().unwrap(), None);
}

/// The owner sends another text, the same one again, or one that everybody can read.
#[test]
fn a_new_text_begins_anew() {
    let scene = Scene::new();
    let site = scene.new_site("garden");
    let _first = scene.once((site, 1), &once(1, "one"), NOW);
    assert_eq!(scene.read(1, NOW, NOW), 1);
    // The files of this one go into the place where the others are, and must not go with them.
    let next = scene.once((site, 2), &once(2, "one"), NOW + 1);
    assert_eq!(text(&next).once, Some(ReadOnce::Unread(id(2))));
    assert_eq!(next.usage, USAGE);
    assert_eq!(scene.to_wipe(NOW + HOUR), Vec::<i64>::new());
    assert_eq!(scene.read(1, NOW, NOW + 2), 0, "the mark of the old one");
    assert_eq!(scene.read(2, NOW, NOW + 2), 1);
    let open = scene.text(site, (3, "two"), NOW + 3);
    assert_eq!((text(&open).once, open.usage), (None, USAGE));
    assert_eq!(scene.guarded(), []);
    assert_eq!(scene.to_wipe(NOW + HOUR), Vec::<i64>::new());
}

/// While its files are on their way into the place, nothing there is deleted.
#[test]
fn a_version_on_its_way_in_waits_for_nothing_and_is_not_wiped() {
    let scene = Scene::new();
    let site = scene.new_site("garden");
    let _text = scene.once((site, 1), &once(1, "one"), NOW);
    let _started = scene.start_record((site, 2), &once(2, "two"), &ctx(NOW));
    assert_eq!(scene.read(1, NOW, NOW), 1);
    let due = NOW + WIPE_AFTER_MS;
    assert_eq!(scene.to_wipe(due), [site], "a draft is elsewhere");
    let _begun = done(Ok(scene.begin(site, 2, None, NOW)));
    assert_eq!(scene.to_wipe(due), Vec::<i64>::new());
    let next = scene.finish(site, 2, NOW);
    assert_eq!(text(&next).once, Some(ReadOnce::Unread(id(2))));
    assert_eq!(text(&next).record, once(2, "two"));
}

/// The app writes the page of a text again, and somebody reads it meanwhile.
#[test]
fn a_page_that_is_written_again_does_not_bring_a_text_back() {
    let read = Some(ReadOnce::Read {
        at: NOW,
        presumed: false,
    });
    for begun in [false, true] {
        let scene = Scene::new();
        let site = scene.new_site("garden");
        let record = once(1, "one");
        let _text = scene.once((site, 1), &record, NOW);
        assert_eq!(scene.to_rewrite(2, NOW), [site]);
        let page = (&record, NEWER);
        let _started = done(scene.db.start_rewrite(site, &draft(2), page, &USAGE, NOW));
        if begun {
            let _begun = done(scene.db.begin_rewrite(site, &draft(2), NOW));
        }
        assert_eq!(scene.read(1, NOW, NOW), 1);
        let version = scene.site(site).version.unwrap();
        assert_eq!(version.text.unwrap().record.title, "");
        if begun {
            // The store may have published it: it is finished, and goes with the rest.
            let site = scene.finish(site, 2, NOW + 1);
            assert_eq!((text(&site).once, site.usage), (read, NOTHING));
            assert_eq!(text(&site).record.title, "");
        } else {
            let step = scene.db.begin_rewrite(site, &draft(2), NOW).unwrap();
            assert_eq!(step, SiteStep::Refused(Refusal::NoVersion));
            let _dropped = scene
                .db
                .drop_version(site, &draft(2), Whose::Everybody, &nobody(NOW))
                .unwrap();
            assert_eq!(text(&scene.site(site)).once, read);
        }
        assert_eq!(scene.to_wipe(NOW + HOUR), [site]);
        assert_eq!(scene.to_rewrite(3, NOW + HOUR), Vec::<i64>::new());
        let page = (&record, NEWER);
        let again = scene.db.start_rewrite(site, &draft(3), page, &USAGE, NOW);
        assert_eq!(again.unwrap(), SiteStep::Refused(Refusal::NoVersion));
    }
    // Without a reader it stays the same text.
    let scene = Scene::new();
    let site = scene.new_site("garden");
    let record = once(1, "one");
    let _text = scene.once((site, 1), &record, NOW);
    let _started = done(
        scene
            .db
            .start_rewrite(site, &draft(2), (&record, NEWER), &USAGE, NOW),
    );
    let _begun = done(scene.db.begin_rewrite(site, &draft(2), NOW));
    let site = scene.finish(site, 2, NOW + 1);
    assert_eq!(text(&site).once, Some(ReadOnce::Unread(id(1))));
    assert_eq!((text(&site).page, site.usage), (NEWER, USAGE));
}

/// An edit link shows the text to whoever has it, as often as they want.
#[test]
fn a_text_that_can_be_read_once_has_no_edit_link() {
    let scene = Scene::new();
    let site = scene.new_site("garden");
    let _open = scene.text(site, (1, "one"), NOW);
    let link = |byte: u8| {
        scene.db.set_edit_link(
            site,
            &token_hash(&Token::from_bytes([byte; 32])),
            Whose::Everybody,
            &ctx(NOW),
        )
    };
    let _set = done(link(1));
    let before = scene.audit().len();
    let TextStart::Started(change, shown) =
        scene.start_record((site, 2), &once(1, "two"), &dry(NOW))
    else {
        panic!("refused");
    };
    assert_eq!((change, shown.edit_link_at), (Change::Updated, None));
    assert_eq!(scene.site(site).edit_link_at, Some(NOW), "a dry run");
    let ended = scene.once((site, 2), &once(1, "two"), NOW + 1);
    assert_eq!(ended.edit_link_at, None);
    assert!(
        scene
            .db
            .find_edit_link(&token_hash(&Token::from_bytes([1; 32])), NOW)
            .unwrap()
            .is_none()
    );
    let by = Some("user:1/session".to_owned());
    assert_eq!(
        scene.audit()[before..],
        [
            (crate::EDIT_LINK_REMOVED.to_owned(), by.clone()),
            (SITE_PUBLISHED.to_owned(), by)
        ]
    );
    let refused = SiteStep::Refused(Refusal::ReadOnce);
    assert_eq!(link(2).unwrap(), refused);
    assert_eq!(scene.read(1, NOW, NOW), 1);
    assert_eq!(link(2).unwrap(), refused);
    let _open = scene.text(site, (3, "three"), NOW);
    let _set = done(link(2));
}

/// The files of a site are for everybody who gets it.
#[test]
fn a_text_that_can_be_read_once_does_not_become_files() {
    let scene = Scene::new();
    let site = scene.new_site("garden");
    let convert = || {
        let to = ToFiles {
            site,
            preconditions: &ANYTHING,
            etag: "one",
            draft: &draft(2),
            usage: USAGE,
        };
        scene.db.start_to_files(&to, &scene.alice, &ctx(NOW))
    };
    let _text = scene.once((site, 1), &once(1, "one"), NOW);
    assert_eq!(convert().unwrap(), stopped(Refusal::ReadOnce));
    assert_eq!(scene.read(1, NOW, NOW), 1);
    assert_eq!(convert().unwrap(), stopped(Refusal::ReadOnce));
}

#[test]
fn a_text_that_is_offline_can_be_read_later_or_counts_as_read_too() {
    let scene = Scene::new();
    let site = scene.new_site("garden");
    let _text = scene.once((site, 1), &once(1, "one"), NOW);
    let _down = done(scene.db.take_site_down(site, Whose::Everybody, &ctx(NOW)));
    assert_eq!(scene.guarded(), []);
    assert_eq!(scene.db.unread_texts().unwrap(), [id(1)]);
    // Read just before it went offline.
    assert_eq!(scene.read(1, NOW, NOW), 1);
    let next = scene.once((site, 2), &once(2, "two"), NOW);
    assert_eq!(next.state, SiteState::Unpublished);
    assert_eq!(scene.audit().last().unwrap().0, SITE_VERSION_STORED);
    assert_eq!(scene.db.presume_read(&nobody(NOW)).unwrap(), 1);
    assert_eq!(scene.db.unread_texts().unwrap(), []);
}

#[test]
fn all_that_nobody_has_read_can_count_as_read() {
    let scene = Scene::new();
    let names = ["garden", "meadow", "river"];
    let sites = names.map(|name| scene.new_site(name));
    for (number, site) in (1_u8..).zip(sites) {
        let _text = scene.once(
            (site, i64::from(number)),
            &once(number, &number.to_string()),
            NOW,
        );
    }
    let open = scene.new_site("open");
    let _open = scene.text(open, (9, "open"), NOW);
    assert_eq!(scene.read(2, NOW, NOW), 1);
    let rows = scene.audit().len();

    // A dry run counts.
    assert_eq!(scene.db.presume_read(&dry(NOW + 5)).unwrap(), 2);
    assert_eq!(scene.db.unread_texts().unwrap(), [id(1), id(3)]);
    assert_eq!(scene.db.presume_read(&nobody(NOW + 5)).unwrap(), 2);
    let how = sites.map(|site| text(&scene.site(site)).once.unwrap());
    let read = |at, presumed| ReadOnce::Read { at, presumed };
    assert_eq!(
        how,
        [read(NOW + 5, true), read(NOW, false), read(NOW + 5, true)]
    );
    assert_eq!(text(&scene.site(open)).once, None);
    let actions = [
        SITE_TEXT_PRESUMED_READ.to_owned(),
        SITE_TEXT_PRESUMED_READ.to_owned(),
    ];
    assert_eq!(
        scene.audit()[rows..]
            .iter()
            .map(|row| &row.0)
            .collect::<Vec<_>>(),
        actions.iter().collect::<Vec<_>>()
    );
    // A new text is not what somebody presumed anything about.
    let _next = scene.once((sites[0], 4), &once(4, "four"), NOW + 6);
    assert_eq!(scene.read(4, NOW + 6, NOW + 6), 1);
    assert_eq!(text(&scene.site(sites[0])).once, Some(read(NOW + 6, false)));
    assert_eq!(scene.db.presume_read(&nobody(NOW + 7)).unwrap(), 0);
}

const OTHER: EdgeOrigin = EdgeOrigin {
    written: Some([5; EDGE_MARK_BYTES]),
    writing: None,
    deleted: false,
};

/// Nobody gets them, nothing is deleted, and the operator can say both.
#[test]
fn a_text_that_nobody_knows_about_is_closed_until_somebody_decides() {
    let scene = Scene::new();
    let sites = ["garden", "meadow"].map(|name| scene.new_site(name));
    for (number, site) in (1_u8..).zip(sites) {
        let _text = scene.once((site, number.into()), &once(number, "one"), NOW);
    }
    let open = scene.new_site("open");
    let _open = scene.text(open, (9, "open"), NOW);
    assert_eq!(scene.read(2, NOW, NOW), 1);
    assert_eq!(scene.db.doubt_unread(&OTHER, &dry(NOW)).unwrap(), 1);
    assert_eq!(scene.db.unknown_texts().unwrap(), 0);
    assert_eq!(scene.db.edge_origin().unwrap(), EdgeOrigin::default());

    let rows = scene.audit().len();
    let before = scene.site(sites[0]);
    assert_eq!(scene.db.doubt_unread(&OTHER, &nobody(NOW + 1)).unwrap(), 1);
    assert_eq!(scene.db.edge_origin().unwrap(), OTHER);
    assert_eq!(scene.db.unknown_texts().unwrap(), 1);
    let closed = scene.site(sites[0]);
    assert_eq!(text(&closed).once, Some(ReadOnce::Unknown(id(1))));
    assert_eq!(text(&closed).record, text(&before).record);
    assert_eq!(closed.usage, USAGE, "its files stay");
    assert_eq!(scene.to_wipe(NOW + HOUR), [sites[1]]);
    let shut: Vec<_> = scene.guarded().into_iter().map(|site| site.once).collect();
    assert_eq!(
        shut,
        [Some(GuardedText::Unknown), Some(GuardedText::Read)],
        "of the other one everybody knows it"
    );
    assert_eq!(text(&scene.site(open)).once, None);
    // A mark that is there all the same decides it, and says when.
    assert_eq!(scene.db.unread_texts().unwrap(), [id(1)]);
    // Once is enough.
    assert_eq!(scene.db.doubt_unread(&OTHER, &nobody(NOW + 2)).unwrap(), 0);

    assert_eq!(scene.db.confirm_unread(&dry(NOW + 3)).unwrap(), 1);
    assert_eq!(scene.db.unknown_texts().unwrap(), 1);
    let served_before = served();
    assert_eq!(scene.db.confirm_unread(&nobody(NOW + 3)).unwrap(), 1);
    assert_ne!(served(), served_before, "`edge` has to be told");
    assert_eq!(scene.db.confirm_unread(&nobody(NOW + 3)).unwrap(), 0);
    let again = scene.site(sites[0]);
    assert_eq!(text(&again).once, Some(ReadOnce::Unread(id(1))));
    assert_eq!(scene.guarded()[0].once, Some(GuardedText::Unread(id(1))));

    assert_eq!(scene.db.doubt_unread(&OTHER, &nobody(NOW + 4)).unwrap(), 1);
    assert_eq!(scene.db.presume_read(&nobody(NOW + 5)).unwrap(), 1);
    assert_eq!(scene.db.unknown_texts().unwrap(), 0);
    let read = ReadOnce::Read {
        at: NOW + 5,
        presumed: true,
    };
    assert_eq!(text(&scene.site(sites[0])).once, Some(read));
    assert_eq!(scene.db.confirm_unread(&nobody(NOW + 6)).unwrap(), 0);
    let actions: Vec<_> = scene.audit()[rows..]
        .iter()
        .map(|row| row.0.clone())
        .collect();
    assert_eq!(
        actions,
        [
            SITE_TEXT_READ_UNKNOWN,
            SITE_TEXT_CONFIRMED_UNREAD,
            SITE_TEXT_READ_UNKNOWN,
            SITE_TEXT_PRESUMED_READ
        ]
    );
    // The mark of one in doubt.
    let _next = scene.once((sites[0], 3), &once(3, "three"), NOW + 7);
    assert_eq!(scene.db.doubt_unread(&OTHER, &nobody(NOW + 7)).unwrap(), 1);
    assert_eq!(scene.read(3, NOW + 6, NOW + 8), 1);
    assert_eq!(scene.db.unknown_texts().unwrap(), 0);
}

/// The copy was made while a version was being published. The start finishes that after the operator, or the app, has settled what is unread.
#[test]
fn a_version_that_is_being_published_is_settled_too() {
    for begun in [false, true] {
        let start = || {
            let scene = Scene::new();
            let site = scene.new_site("garden");
            let started = scene.start_record((site, 1), &once(1, "one"), &ctx(NOW));
            assert!(matches!(started, TextStart::Started(..)));
            if begun {
                let _begun = done(Ok(scene.begin(site, 1, None, NOW)));
            }
            assert_eq!(scene.db.unread_texts().unwrap(), []);
            assert!(scene.db.has_unread_texts().unwrap());
            (scene, site)
        };
        let finish = |scene: &Scene, site| {
            if !begun {
                let _begun = done(Ok(scene.begin(site, 1, None, NOW + 2)));
            }
            scene.finish(site, 1, NOW + 2)
        };
        let guarded = |scene: &Scene| scene.guarded()[0].once.unwrap();

        let (scene, site) = start();
        assert_eq!(scene.db.presume_read(&dry(NOW)).unwrap(), 1);
        assert_eq!(scene.db.presume_read(&nobody(NOW + 1)).unwrap(), 1);
        assert_eq!(scene.db.presume_read(&nobody(NOW + 1)).unwrap(), 0);
        assert!(!scene.db.has_unread_texts().unwrap());
        let version = scene.site(site).version.unwrap().text.unwrap();
        assert!(version.record.title.is_empty() && version.record.files.is_empty());
        let read = finish(&scene, site);
        let at = NOW + 2;
        assert_eq!(
            (text(&read).once, read.usage),
            (Some(ReadOnce::Read { at, presumed: true }), NOTHING)
        );
        assert_eq!(guarded(&scene), GuardedText::Read);
        assert_eq!(scene.to_wipe(at + WIPE_AFTER_MS), [site]);

        for confirmed in [false, true] {
            let (scene, site) = start();
            assert_eq!(scene.db.doubt_unread(&OTHER, &nobody(NOW + 1)).unwrap(), 1);
            assert_eq!(scene.db.doubt_unread(&OTHER, &nobody(NOW + 1)).unwrap(), 0);
            assert_eq!(scene.db.unknown_texts().unwrap(), 1);
            if confirmed {
                assert_eq!(scene.db.confirm_unread(&nobody(NOW + 1)).unwrap(), 1);
                assert_eq!(scene.db.unknown_texts().unwrap(), 0);
            }
            let there = finish(&scene, site);
            assert_eq!(text(&there).record, once(1, "one"));
            assert_eq!(there.usage, USAGE);
            let (state, shown) = if confirmed {
                (ReadOnce::Unread(id(1)), GuardedText::Unread(id(1)))
            } else {
                (ReadOnce::Unknown(id(1)), GuardedText::Unknown)
            };
            assert_eq!(text(&there).once, Some(state));
            assert_eq!(guarded(&scene), shown);
            // What comes after it is a new text.
            let next = scene.once((site, 2), &once(2, "two"), NOW + 3);
            assert_eq!(text(&next).once, Some(ReadOnce::Unread(id(2))));
        }
    }
    // One that everybody can read is none of them, and neither are files.
    let scene = Scene::new();
    let site = scene.new_site("garden");
    let _started = scene.start_record((site, 1), &record("one"), &ctx(NOW));
    assert!(!scene.db.has_unread_texts().unwrap());
    assert_eq!(scene.db.presume_read(&nobody(NOW)).unwrap(), 0);
    assert_eq!(scene.db.doubt_unread(&OTHER, &nobody(NOW)).unwrap(), 0);
}

/// The app writes the page of a text again while nobody gets it. It stays closed, and stays one text.
#[test]
fn a_page_that_is_written_again_opens_nothing() {
    let scene = Scene::new();
    let site = scene.new_site("garden");
    let record = once(1, "one");
    let _text = scene.once((site, 1), &record, NOW);
    let page = (&record, NEWER);
    let _started = done(scene.db.start_rewrite(site, &draft(2), page, &USAGE, NOW));
    assert_eq!(scene.db.doubt_unread(&OTHER, &nobody(NOW)).unwrap(), 1);
    assert_eq!(scene.db.unknown_texts().unwrap(), 1);
    let _begun = done(scene.db.begin_rewrite(site, &draft(2), NOW));
    let written = scene.finish(site, 2, NOW + 1);
    assert_eq!(text(&written).once, Some(ReadOnce::Unknown(id(1))));
    assert_eq!(text(&written).page, NEWER);
    assert_eq!(scene.db.confirm_unread(&nobody(NOW)).unwrap(), 1);
    assert_eq!(scene.guarded()[0].once, Some(GuardedText::Unread(id(1))));
}

/// [`EdgeOrigin`] follows the marks, but does not forget with them.
#[test]
fn the_origin_follows_the_marks_and_outlives_new_keys() {
    use crate::EdgeMarks;

    let scene = Scene::new();
    let db = &scene.db;
    let marks = |last: Option<u8>, next: Option<u8>| EdgeMarks {
        last: last.map(|byte| [byte; EDGE_MARK_BYTES]),
        next: next.map(|byte| [byte; EDGE_MARK_BYTES]),
    };
    let origin = |written: Option<u8>, writing: Option<u8>, deleted| EdgeOrigin {
        written: written.map(|byte| [byte; EDGE_MARK_BYTES]),
        writing: writing.map(|byte| [byte; EDGE_MARK_BYTES]),
        deleted,
    };
    let move_to = |from: &EdgeMarks, to: &EdgeMarks| {
        assert!(db.move_edge_marks(from, to).unwrap());
        db.edge_origin().unwrap()
    };
    let none = marks(None, None);
    assert_eq!(db.edge_origin().unwrap(), origin(None, None, false));
    let one = marks(None, Some(1));
    assert_eq!(move_to(&none, &one), origin(None, Some(1), false));
    let first = marks(Some(1), None);
    assert_eq!(move_to(&one, &first), origin(Some(1), None, false));
    // The app is about to delete the file.
    db.set_edge_origin(&origin(Some(1), None, true)).unwrap();
    db.replace_pass_keys(&ctx(NOW)).unwrap();
    assert_eq!(db.edge_marks().unwrap(), none);
    assert_eq!(db.edge_origin().unwrap(), origin(Some(1), None, true));
    let two = marks(None, Some(2));
    assert_eq!(move_to(&none, &two), origin(Some(1), Some(2), true));
    assert_eq!(
        move_to(&two, &marks(Some(2), None)),
        origin(Some(2), None, false)
    );
    assert!(!db.move_edge_marks(&none, &two).unwrap());
    assert_eq!(db.edge_origin().unwrap(), origin(Some(2), None, false));
}

#[test]
fn a_file_of_another_database_and_one_that_is_gone_are_told_from_our_own() {
    let origin = |written, writing, deleted| EdgeOrigin {
        written,
        writing,
        deleted,
    };
    let (one, two, other) = ([1; 16], [2; 16], [3; 16]);
    // A first start, and an update of an instance that never had such a file.
    assert!(origin(None, None, false).left(None));
    assert!(origin(None, Some(two), false).left(None));
    assert!(!origin(None, None, false).left(Some(&other)));
    for deleted in [false, true] {
        let ours = origin(Some(one), Some(two), deleted);
        assert!(ours.left(Some(&one)) && ours.left(Some(&two)));
        assert!(!ours.left(Some(&other)));
        assert_eq!(ours.left(None), deleted);
    }
}

/// A row that says less than the build needs is none that everybody can read.
#[test]
fn an_id_that_cannot_be_read_serves_nothing() {
    let scene = Scene::new();
    let site = scene.new_site("garden");
    let _text = scene.once((site, 1), &once(1, "one"), NOW);
    scene.sql("UPDATE site_texts SET read_id = 'zz345678901234567890123456789012'");
    let serving = scene.db.serving().unwrap();
    assert!(serving.guarded.is_empty() && serving.routes.is_empty());
    assert_eq!(scene.db.unread_texts().unwrap(), []);
    assert_eq!(scene.db.presume_read(&nobody(NOW)).unwrap(), 0);
    for wrong in [
        "read_id = NULL, read_at = 1",
        "read_id = 'short'",
        "read_presumed = 1",
        "read_presumed = 2, read_at = 1",
        "wipe_at = 1",
        "read_unknown = 2",
        "read_unknown = 1, read_at = 1",
        "read_unknown = 1, read_id = NULL",
    ] {
        let conn = scene.db.lock().unwrap();
        let sql = format!("UPDATE site_texts SET {wrong}");
        assert!(conn.execute(&sql, []).is_err(), "{wrong}");
    }
}
