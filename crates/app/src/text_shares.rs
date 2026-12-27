//! How much of the memory for texts one of them takes, and how much there is (#539, ADR 0067).
//!
//! - **It is counted in shares.** One share is what the largest text of an instance with the defaults needs. A larger text takes more of them, so
//!   fewer run at once.
//! - **How many there are follows the largest text that the instance can have now** (`Room`), so an instance that changes nothing reserves
//!   nothing for larger ones. There are always as many as the largest text takes, and some for the others besides it.
//! - **A text keeps the shares that it took until it is done**, whatever the admin changes meanwhile. The new setting counts for the next
//!   one that asks. After a step down it waits until enough of the old ones are done; after a step up there is more room at once.

use stuffcloud_core::site_text::TextRecord;
use stuffcloud_core::text_settings::TextSettings;
use stuffcloud_db::{Database, DbError, Site};

/// The bytes of a text that one share is for.
const SHARE_BYTES: u64 = 2_000_000;

/// The shares of the largest text that an admin can allow.
const MOST: usize = 5;

/// What JSON needs around a text: the names, the title, and spaces between them.
const AROUND: u64 = 256 * 1024;

/// All of the memory for renderings, in permits. Every [`Room::renderings`] divides it, so each share is a whole number of them.
pub(crate) const RENDERING_PERMITS: u32 = 60;

/// The most bytes of a body with a text of this size (`size_of`). JSON writes a character in up to three times its bytes (`\u00e4`). Only for a
/// control character it needs six for one, and the size of a text with many of them says so. So whatever a `GET` answers can be sent back.
#[must_use]
pub const fn body_bytes(text_bytes: u64) -> u64 {
    text_bytes.saturating_mul(3).saturating_add(AROUND)
}

/// The size of a text with these files: their bytes, or a third of what they are as JSON when that is more, because of control characters. An
/// answer is JSON, so this and not the number of bytes says how much memory it takes.
pub(crate) fn size_of<'a>(contents: impl Iterator<Item = &'a str>) -> u64 {
    let (mut raw, mut json) = (0_u64, 0_u64);
    for content in contents {
        raw = raw.saturating_add(u64::try_from(content.len()).unwrap_or(u64::MAX));
        json = content.bytes().fold(json, |sum, byte| {
            sum.saturating_add(match byte {
                b'"' | b'\\' | b'\n' | b'\r' | b'\t' | 8 | 12 => 2,
                0..=31 => 6,
                _ => 1,
            })
        });
    }
    raw.max(json.div_ceil(3))
}

/// How much one text takes, in shares: at least one, and at most those of the largest text there can be.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Shares(usize);

impl Shares {
    pub(crate) const ONE: Self = Self(1);

    /// Those of a text of this size ([`size_of`]).
    pub(crate) fn of_text(bytes: u64) -> Self {
        let shares = usize::try_from(bytes.div_ceil(SHARE_BYTES)).unwrap_or(usize::MAX);
        Self(shares.clamp(1, MOST))
    }

    /// Those of the largest text that a body of so many bytes can have.
    pub(crate) fn of_body(bytes: u64) -> Self {
        Self::of_text(bytes.saturating_sub(AROUND).div_ceil(3))
    }

    pub(crate) const fn count(self) -> usize {
        self.0
    }

    /// As a factor for a time.
    pub(crate) fn times(self) -> u32 {
        u32::try_from(self.0).unwrap_or(u32::MAX)
    }
}

/// What a stored text takes. A text of the time before its size was noted has at most what was the most then, and that is one share.
pub(crate) fn stored_size(record: &TextRecord) -> u64 {
    record.size.unwrap_or(SHARE_BYTES)
}

/// The settings of texts to see how much memory there is. While they cannot be read the defaults count here: no text is stored then, but those
/// that are there can be read.
pub(crate) fn usual_settings(db: &Database) -> Result<TextSettings, DbError> {
    match db.text_settings() {
        Err(DbError::Corrupt(_)) => Ok(TextSettings::default()),
        other => other,
    }
}

/// How many shares there are, for an instance where this is the largest text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Room {
    bytes: u64,
}

impl Room {
    /// The one of the instance. A `text` that is stored already may be larger than the admin allows now, and has to fit too.
    pub(crate) fn of(settings: &TextSettings, text: Option<&TextRecord>) -> Self {
        Self {
            bytes: settings.text_bytes().max(text.map_or(0, stored_size)),
        }
    }

    /// As [`Room::of`], for the text of `site`.
    pub(crate) fn read(db: &Database, site: &Site) -> Result<Self, DbError> {
        Ok(Self::of(
            &usual_settings(db)?,
            site.text.as_ref().map(|text| &text.record),
        ))
    }

    /// The bytes of the largest text.
    pub(crate) const fn bytes(self) -> u64 {
        self.bytes
    }

    /// The shares of the largest text.
    pub(crate) fn largest(self) -> Shares {
        Shares::of_text(self.bytes)
    }

    /// Those for bodies, on their way in or waiting for their turn: in all, and for one account. One account has room for the largest text, and
    /// it takes four accounts to hold all of it, or two when both have given away an edit link: the links of an account have as much of their own.
    pub(crate) fn bodies(self) -> (usize, usize) {
        let own = self.largest().count().max(2);
        (own.saturating_mul(3).saturating_add(2), own)
    }

    /// Those for renderings. Nothing that a client does makes one longer, so the largest text may take them all.
    pub(crate) fn renderings(self) -> usize {
        self.largest().count().max(2)
    }

    /// Those for answers, when there are `usual` with the defaults: whoever reads the largest text leaves the others what they had besides
    /// the usual one.
    pub(crate) fn answers(self, usual: usize) -> usize {
        usual.saturating_add(self.largest().count().saturating_sub(1))
    }

    /// The permits of [`RENDERING_PERMITS`] that a rendering of `shares` needs.
    ///
    /// They are its part of what there is **now**. So all that run have at most the whole together, also those that
    /// began under another setting, and nobody has to count again when the setting changes.
    pub(crate) fn permits(self, shares: Shares) -> u32 {
        let all = u32::try_from(self.renderings()).unwrap_or(u32::MAX);
        RENDERING_PERMITS
            .saturating_mul(shares.times())
            .div_ceil(all)
            .min(RENDERING_PERMITS)
    }
}

#[cfg(test)]
mod tests {
    use stuffcloud_core::text_settings::{KILOBYTE, MOST_TEXT_KILOBYTES};

    use super::*;

    fn room(kilobytes: u32) -> Room {
        let settings = TextSettings {
            text_kilobytes: kilobytes,
            ..TextSettings::default()
        };
        Room::of(&settings, None)
    }

    #[test]
    fn a_share_is_the_largest_text_of_the_defaults() {
        assert_eq!(TextSettings::default().text_bytes(), SHARE_BYTES);
        assert_eq!(room(MOST_TEXT_KILOBYTES).largest(), Shares(MOST));
        assert_eq!(u64::from(MOST_TEXT_KILOBYTES) * KILOBYTE, SHARE_BYTES * 5);
        for (bytes, shares) in [
            (0, 1),
            (1, 1),
            (2_000_000, 1),
            (2_000_001, 2),
            (4_000_000, 2),
            (4_000_001, 3),
            (10_000_000, 5),
            (10_000_001, 5),
            (u64::MAX, 5),
        ] {
            assert_eq!(Shares::of_text(bytes), Shares(shares), "{bytes}");
            // Exactly the body that such a text can need takes as much.
            assert_eq!(Shares::of_body(body_bytes(bytes)), Shares(shares));
        }
        assert_eq!(body_bytes(2_000_000), 6_262_144);
        assert_eq!(Shares::of_body(0), Shares::ONE);
        assert_eq!(Shares::of_body(body_bytes(2_000_000) + 1), Shares(2));
        assert_eq!((Shares(3).count(), Shares(3).times()), (3, 3));
    }

    /// The defaults, and everything below them, are what there was before a text could be larger.
    #[test]
    fn the_room_follows_the_setting() {
        for (kilobytes, bodies, renderings, answers) in [
            (1, (8, 2), 2, 4),
            (2000, (8, 2), 2, 4),
            (2001, (8, 2), 2, 5),
            (4000, (8, 2), 2, 5),
            (6000, (11, 3), 3, 6),
            (8000, (14, 4), 4, 7),
            (10_000, (17, 5), 5, 8),
        ] {
            let room = room(kilobytes);
            assert_eq!(room.bytes(), u64::from(kilobytes) * 1000);
            assert_eq!(room.bodies(), bodies, "{kilobytes}");
            assert_eq!(room.renderings(), renderings, "{kilobytes}");
            assert_eq!(room.answers(4), answers, "{kilobytes}");
            let largest = room.largest();
            assert!(largest.count() <= bodies.1 && largest.count() <= renderings);
            // Every share is a whole number of permits, and all of them together are everything.
            let one = room.permits(Shares::ONE);
            assert_eq!(usize::try_from(one).unwrap() * renderings, 60);
            assert_eq!(room.permits(largest), one * largest.times());
            assert_eq!(room.permits(Shares(MOST)), RENDERING_PERMITS);
        }
        assert_eq!(room(2000).permits(Shares::ONE), 30);
        assert_eq!(room(10_000).permits(Shares(2)), 24);
    }

    /// The finding: control characters are six bytes in JSON, so a text of them took twice the memory of its shares.
    #[test]
    fn the_size_is_what_the_json_needs() {
        let size = |content: &str| size_of([content].into_iter());
        assert_eq!(size_of(std::iter::empty()), 0);
        assert_eq!(size_of(["ab", "\u{e4}"].into_iter()), 4);
        for piece in ["\u{0}", "\u{1b}", "\u{1f}"] {
            assert_eq!(size(&piece.repeat(3)), 6, "{piece:?}");
        }
        assert_eq!(size("\u{1}a"), 3, "seven bytes, rounded up");
        for piece in [
            "\"", "\\", "\n", "\r", "\t", "\u{8}", "\u{c}", " ", "a", "\u{7f}", "\u{e4}",
        ] {
            let text = piece.repeat(5);
            assert_eq!(size(&text), u64::try_from(text.len()).unwrap(), "{piece:?}");
        }
        // It is the JSON of an answer, whatever is in the text. The quotes are around it.
        for number in 0..=0xff {
            let text = char::from_u32(number).unwrap().to_string().repeat(3);
            let json = serde_json::to_string(&text).unwrap().len() - 2;
            let larger = json.div_ceil(3).max(text.len());
            assert_eq!(size(&text), u64::try_from(larger).unwrap(), "{number}");
        }
    }

    #[test]
    fn a_text_that_is_stored_fits_whatever_is_allowed_now() {
        let mut record = TextRecord {
            title: String::new(),
            files: Vec::new(),
            pictures: false,
            once: None,
            size: None,
            etag: String::new(),
        };
        let small = TextSettings {
            text_kilobytes: 1,
            ..TextSettings::default()
        };
        // Its size was not noted, so it is taken for the largest one of that time.
        assert_eq!(Room::of(&small, Some(&record)).bytes(), 2_000_000);
        record.size = Some(9_000_000);
        assert_eq!(Room::of(&small, Some(&record)).largest(), Shares(5));
        record.size = Some(10);
        assert_eq!(Room::of(&small, Some(&record)).bytes(), 1000);
    }
}
