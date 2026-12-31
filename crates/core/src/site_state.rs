//! The states of a hosted site (H-05, SPEC 8.2, ADR 0056): which there are, what leads from one to the next, and what
//! each means for the web server, the files and the clock. The database applies only what [`Life::after`] allows.
//!
//! ```text
//!           publish                end                  grace is over
//!  draft ────────────► published ─────────► expired ─────────────────► (deleted)
//!                       │     ▲              │   │
//!             take down │     │ put up       │   └─ new end ─► published
//!                       ▼     │              │
//!                      unpublished ◄─────────┘ take down
//! ```
//!
//! - **Only `published` is served.** In every other state the files may lie in their place all the same.
//! - **A version on its way in** ([`Version`]) has states of its own next to that of the site: a new one replaces an
//!   old one that stays as it is until then (ADR 0049, addenda). `Publishing` is written right before the publish in
//!   the store, and only in it does a missing draft mean that the publish has happened.
//! - **Deleting is possible in every state** and ends the life; [`Life::leaves`] says which files it can leave.
//! - **Two clocks.** The end of a site is a time of day, compared with the clock of now. How long the site is kept
//!   after that is counted by [`GraceClock`], which no single wrong reading can move far: only that deletes for good.

use std::fmt;

use serde::Serialize;

use crate::lifetime::End;
use crate::session::{HOUR_MS, UnknownName};

/// The state of a site. Deleted is none of them: a deleted site has no row, only files that have to go.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "lowercase")]
pub enum SiteState {
    /// Nothing of it was ever published.
    Draft,
    /// The web server serves it, unless its zone is switched off or its account disabled.
    Published,
    /// Its end came while it was published. Its files are kept for a while, and a new end brings it back.
    Expired,
    /// Somebody took it offline. Only somebody puts it up again, never a new end. Its lifetime goes on.
    Unpublished,
}

impl SiteState {
    /// All of them.
    pub const ALL: [Self; 4] = [
        Self::Draft,
        Self::Published,
        Self::Expired,
        Self::Unpublished,
    ];

    /// The stored name.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Draft => "draft",
            Self::Published => "published",
            Self::Expired => "expired",
            Self::Unpublished => "unpublished",
        }
    }

    /// Parses a stored name.
    ///
    /// # Errors
    ///
    /// [`UnknownName`] for any other text.
    pub fn parse(text: &str) -> Result<Self, UnknownName> {
        Self::ALL
            .into_iter()
            .find(|state| state.as_str() == text)
            .ok_or_else(|| UnknownName(text.to_owned()))
    }
}

/// The version of a site that is on its way in. A site has one at most.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Version {
    /// Its files arrive. A missing draft in the store was never made.
    Draft,
    /// An archive is unpacked into it (#52, ADR 0065). It is all or nothing: nobody else changes or publishes it, and one that was
    /// cut off is dropped.
    Filling,
    /// The store publishes it, or did. A missing draft in the store means "done".
    Publishing {
        /// Whether the site is online afterwards. Somebody who takes the site offline meanwhile clears it.
        goes_online: bool,
        /// The end that the site gets with this version; `None`: it keeps its own. Until the publish is finished it
        /// says nothing about the site, so one that fails leaves the site as it was.
        end: Option<End>,
    },
}

/// When something happens, by both clocks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Moment {
    /// The clock of now (UTC milliseconds since 1970).
    pub now: i64,
    /// What [`GraceClock`] shows.
    pub grace: i64,
}

/// Everything about a site that its life depends on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Life {
    /// Its state.
    pub state: SiteState,
    /// From when on it is over; `None`: never, or not known yet in a draft.
    pub expires_at: Option<i64>,
    /// What [`GraceClock`] showed when the site was over: from there on the grace counts. `None`: it is not.
    pub grace_from: Option<i64>,
    /// The version on its way in.
    pub version: Option<Version>,
}

/// What happens to a site.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event {
    /// Somebody starts a new version.
    StartVersion,
    /// Somebody starts a new version and sends all of it as an archive.
    StartFilling,
    /// The archive is unpacked as a whole. It is a version like any other from now on.
    FinishFilling,
    /// The archive was refused or did not come as a whole.
    FailFilling,
    /// Somebody drops the new version.
    DropVersion,
    /// The publish of the new version begins. `end` is the end of the site from its finish on; `None` keeps the one it has.
    BeginPublish {
        /// See above.
        end: Option<End>,
    },
    /// As [`Event::BeginPublish`], but a site that somebody took offline stays offline: for a text, which is replaced as a
    /// whole, and for its page when the app writes it again (ADR 0067).
    BeginReplace {
        /// See above.
        end: Option<End>,
    },
    /// The store has published the version.
    FinishPublish,
    /// The store has refused the version, and it is still a draft.
    FailPublish,
    /// Somebody takes the site offline.
    TakeDown,
    /// Somebody puts the version up again that was taken offline.
    PutUp,
    /// Somebody chooses another end. That of a site that is over brings it back.
    SetEnd(End),
    /// The clock is looked at.
    Tick,
}

/// Why an event is refused; nothing changes then.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    /// There is a new version already.
    VersionExists,
    /// There is no new version.
    NoVersion,
    /// The new version is being published.
    Publishing,
    /// An archive is being unpacked into the new version.
    Filling,
    /// No publish has begun.
    NotPublishing,
    /// The site was never published.
    NeverPublished,
    /// The site needs a new end: it has none yet, or it is over.
    NeedsEnd,
    /// The new end is not in the future.
    EndPassed,
    /// The site is a text, so it has no versions that somebody fills with files.
    Text,
    /// The site has files of its own, and nobody said that a text may take their place.
    Files,
    /// The site is no text, so there is nothing that an edit link could open or that could become files.
    NoText,
    /// The text can be read once, and what was asked for would show it a second time.
    ReadOnce,
    /// No moderator blocks the site, so there is nothing to object to.
    NotBlocked,
    /// The owner has sent an appeal against this block already.
    Appealed,
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::VersionExists => f.write_str("the site has a new version already"),
            Self::NoVersion => f.write_str("the site has no new version"),
            Self::Publishing => f.write_str("the new version is being published"),
            Self::Filling => {
                f.write_str("an archive is being unpacked into the new version; dropping the version stops that")
            }
            Self::NotBlocked => f.write_str("no moderator has blocked the site"),
            Self::Appealed => f.write_str(
                "there is an appeal against this block already, and a moderator can read it",
            ),
            Self::NotPublishing => f.write_str("no publish of the site has begun"),
            Self::NeverPublished => f.write_str("the site was never published"),
            Self::NeedsEnd => f.write_str("the site needs a new end"),
            Self::EndPassed => f.write_str("the new end is not in the future"),
            Self::Text => f.write_str(
                "the site is a text: it takes no files, and is replaced as a whole at its address with /text; /text/to-files makes it a site with files",
            ),
            Self::Files => f.write_str(
                "the site has files of its own: a text takes their place only with replace_files=true, and they are gone then",
            ),
            Self::NoText => f.write_str("the site is not a text"),
            Self::ReadOnce => f.write_str(
                "the text can be read once: it has no edit link and does not become files, because that would show it again; send it with once=false first",
            ),
        }
    }
}

impl std::error::Error for Refusal {}

/// Which files a site can leave when it is deleted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Leaves {
    /// Those in its place, under its name: nobody may have the name before they are gone.
    pub site: bool,
    /// Those of a draft.
    pub draft: bool,
}

/// Whether an end has come: from that moment on the site is over.
const fn is_over(expires_at: Option<i64>, now: i64) -> bool {
    match expires_at {
        Some(at) => at <= now,
        None => false,
    }
}

impl Life {
    /// The life of a site that has just been made.
    pub const NEW: Self = Self {
        state: SiteState::Draft,
        expires_at: None,
        grace_from: None,
        version: None,
    };

    /// Whether the web server may serve it, as far as the site itself goes.
    #[must_use]
    pub const fn is_served(&self) -> bool {
        matches!(self.state, SiteState::Published)
    }

    /// Which files it can leave when it is deleted now.
    #[must_use]
    pub const fn leaves(&self) -> Leaves {
        let publishing = matches!(self.version, Some(Version::Publishing { .. }));
        Leaves {
            site: publishing || !matches!(self.state, SiteState::Draft),
            draft: self.version.is_some(),
        }
    }

    fn start(self, version: Version) -> Result<Self, Refusal> {
        match self.version {
            None => Ok(Self {
                version: Some(version),
                ..self
            }),
            Some(_) => Err(Refusal::VersionExists),
        }
    }

    fn end_filling(self, version: Option<Version>) -> Result<Self, Refusal> {
        match self.version {
            Some(Version::Filling) => Ok(Self { version, ..self }),
            _ => Err(Refusal::NoVersion),
        }
    }

    fn begin(self, end: Option<End>, goes_online: bool, at: Moment) -> Result<Self, Refusal> {
        match self.version {
            None => return Err(Refusal::NoVersion),
            Some(Version::Publishing { .. }) => return Err(Refusal::Publishing),
            Some(Version::Filling) => return Err(Refusal::Filling),
            Some(Version::Draft) => {}
        }
        match end {
            Some(end) if is_over(end.millis(), at.now) => return Err(Refusal::EndPassed),
            None if self.state == SiteState::Draft
                || self.grace_from.is_some()
                || is_over(self.expires_at, at.now) =>
            {
                return Err(Refusal::NeedsEnd);
            }
            _ => {}
        }
        Ok(Self {
            version: Some(Version::Publishing { goes_online, end }),
            // Somebody wants to keep a site that is over: it is not deleted under the publish.
            grace_from: self.grace_from.map(|_before| at.grace),
            ..self
        })
    }

    fn finish(self, at: Moment) -> Result<Self, Refusal> {
        let Some(Version::Publishing { goes_online, end }) = self.version else {
            return Err(Refusal::NotPublishing);
        };
        let expires_at = end.map_or(self.expires_at, End::millis);
        // A publish that was cut off can be finished after the end of the site. Then nobody gets to see it.
        let over = is_over(expires_at, at.now);
        Ok(Self {
            state: match (goes_online, over) {
                (false, _) => SiteState::Unpublished,
                (true, false) => SiteState::Published,
                (true, true) => SiteState::Expired,
            },
            expires_at,
            grace_from: over.then_some(at.grace),
            version: None,
        })
    }

    fn take_down(self) -> Result<Self, Refusal> {
        let version = match self.version {
            Some(Version::Publishing { end, .. }) => Some(Version::Publishing {
                goes_online: false,
                end,
            }),
            _ if self.state == SiteState::Draft => return Err(Refusal::NeverPublished),
            other => other,
        };
        Ok(Self {
            state: match self.state {
                SiteState::Draft => SiteState::Draft,
                _ => SiteState::Unpublished,
            },
            version,
            ..self
        })
    }

    fn put_up(self, now: i64) -> Result<Self, Refusal> {
        if self.state == SiteState::Draft {
            return Err(Refusal::NeverPublished);
        }
        if self.grace_from.is_some() || is_over(self.expires_at, now) {
            return Err(Refusal::NeedsEnd);
        }
        Ok(Self {
            state: SiteState::Published,
            version: self.version.map(|version| match version {
                Version::Publishing { end, .. } => Version::Publishing {
                    goes_online: true,
                    end,
                },
                other => other,
            }),
            ..self
        })
    }

    fn set_end(self, end: End, now: i64) -> Result<Self, Refusal> {
        if self.state == SiteState::Draft {
            return Err(Refusal::NeverPublished);
        }
        if is_over(end.millis(), now) {
            return Err(Refusal::EndPassed);
        }
        Ok(Self {
            state: match self.state {
                SiteState::Expired => SiteState::Published,
                other => other,
            },
            expires_at: end.millis(),
            grace_from: None,
            // Chosen after the one of a version that is being published, so it counts.
            version: self.version.map(|version| match version {
                Version::Publishing { goes_online, .. } => Version::Publishing {
                    goes_online,
                    end: None,
                },
                other => other,
            }),
        })
    }

    fn tick(self, at: Moment) -> Self {
        let kept = self.state == SiteState::Draft || self.grace_from.is_some();
        if kept || !is_over(self.expires_at, at.now) {
            return self;
        }
        Self {
            state: match self.state {
                SiteState::Published => SiteState::Expired,
                other => other,
            },
            grace_from: Some(at.grace),
            ..self
        }
    }

    /// The life after `event`. An event that finds everything as it would make it changes nothing.
    ///
    /// # Errors
    ///
    /// The [`Refusal`]; the life stays as it is.
    pub fn after(self, event: Event, at: Moment) -> Result<Self, Refusal> {
        match event {
            Event::StartVersion => self.start(Version::Draft),
            Event::StartFilling => self.start(Version::Filling),
            Event::FinishFilling => self.end_filling(Some(Version::Draft)),
            Event::FailFilling => self.end_filling(None),
            Event::DropVersion => match self.version {
                None => Err(Refusal::NoVersion),
                Some(Version::Publishing { .. }) => Err(Refusal::Publishing),
                Some(Version::Draft | Version::Filling) => Ok(Self {
                    version: None,
                    ..self
                }),
            },
            Event::BeginPublish { end } => self.begin(end, true, at),
            Event::BeginReplace { end } => {
                self.begin(end, self.state != SiteState::Unpublished, at)
            }
            Event::FinishPublish => self.finish(at),
            Event::FailPublish => match self.version {
                Some(Version::Publishing { .. }) => Ok(Self {
                    version: Some(Version::Draft),
                    ..self
                }),
                _ => Err(Refusal::NotPublishing),
            },
            Event::TakeDown => self.take_down(),
            Event::PutUp => self.put_up(at.now),
            Event::SetEnd(end) => self.set_end(end, at.now),
            Event::Tick => Ok(self.tick(at)),
        }
    }
}

/// The most [`GraceClock`] moves from one reading to the next.
pub const MAX_GRACE_STEP_MS: i64 = HOUR_MS;

/// The clock that says how long sites have been kept after their end. It adds up the time between readings, never
/// backwards and at most [`MAX_GRACE_STEP_MS`] at a time. So one wrong reading, however far ahead or behind, takes an
/// hour of the grace at most, and time in which the app does not run hardly counts.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct GraceClock {
    /// What it shows, in milliseconds. It means nothing but the difference to another reading.
    pub shows: i64,
    /// The clock of now at the last reading; `None`: it was never read.
    pub read_at: Option<i64>,
}

impl GraceClock {
    /// The clock read at `now`.
    #[must_use]
    pub fn read(self, now: i64) -> Self {
        let passed = self
            .read_at
            .map_or(0, |last| now.saturating_sub(last))
            .clamp(0, MAX_GRACE_STEP_MS);
        Self {
            shows: self.shows.saturating_add(passed),
            read_at: Some(now),
        }
    }
}

#[cfg(test)]
#[path = "site_state_tests.rs"]
mod tests;
