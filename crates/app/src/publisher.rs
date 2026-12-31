//! Who puts files into a site (#54, ADR 0083): an account into one of its own, or whoever has the key of a site that was made without one.
//! What [`crate::site_files`] and [`crate::site_texts`] do is the same for both. What differs is here: how the site is found, whose limits and places count, and what
//! an answer says when there is no such site.

use axum::http::request::Parts;
use stuffcloud_core::hosting::SiteClass;
use stuffcloud_core::site_state::Refusal;
use stuffcloud_db::{Change, Database, Site, SiteHolder, SiteStep, Whose};

use crate::auth::{Authentication, KeyCaller, site_key_refused};
use crate::held_time::Holder;
use crate::hosting::{Hosting, Place};
use crate::problem::{Problem, ProblemKind};
use crate::sites::{Host, SiteKeyPath, failed, find, stepped};
use crate::state::AppState;
use crate::strangers::StrangerPlace;

/// Which site a request is about.
#[derive(Debug, Clone)]
pub(crate) enum SiteRef {
    /// The site with this key, if it is one of the account that asks.
    Named(SiteKeyPath),
    /// The site of the key in the header `Authorization`.
    OfKey,
}

/// Who puts files into a site, and which one.
#[derive(Debug, Clone)]
pub(crate) enum Publisher {
    /// An account.
    Account(Host, SiteKeyPath),
    /// Whoever has the key.
    Key(KeyCaller),
}

/// A place that is given back when it is dropped.
#[derive(Debug)]
pub(crate) enum Held {
    Account { _place: Place },
    Stranger { _place: StrangerPlace },
}

impl SiteRef {
    /// Who asks. The guard has let nobody else in.
    pub(crate) fn publisher(self, parts: &Parts) -> Result<Publisher, Problem> {
        match self {
            Self::Named(key) => Ok(Publisher::Account(Host::of(parts)?, key)),
            Self::OfKey => key_caller(parts).map(Publisher::Key),
        }
    }
}

/// The key of a request to a route that needs one.
pub(crate) fn key_caller(parts: &Parts) -> Result<KeyCaller, Problem> {
    match Authentication::of(parts) {
        Authentication::SiteKey(caller) => Ok(caller),
        _ => Err(site_key_refused()),
    }
}

impl Publisher {
    pub(crate) fn find(&self, db: &Database) -> Result<Site, Problem> {
        match self {
            Self::Account(host, key) => find(db, key, host.whose()),
            Self::Key(key) => db
                .site_by_id(key.site, Whose::Keyed(key.site))
                .map_err(failed)?
                .ok_or_else(|| self.unknown()),
        }
    }

    /// The answer when there is no such site.
    pub(crate) fn unknown(&self) -> Problem {
        match self {
            Self::Account(_, key) => key.unknown(),
            Self::Key(_) => site_key_refused(),
        }
    }

    pub(crate) fn holder(&self) -> SiteHolder<'_> {
        match self {
            Self::Account(host, _) => SiteHolder::Account(host.owner()),
            Self::Key(key) => SiteHolder::Key(key.site),
        }
    }

    pub(crate) const fn whose(&self) -> Whose {
        match self {
            Self::Account(host, _) => host.whose(),
            Self::Key(key) => Whose::Keyed(key.site),
        }
    }

    /// Whose time and places count for a text.
    pub(crate) const fn times(&self) -> Holder {
        match self {
            Self::Account(host, _) => Holder::Account(host.user_id()),
            Self::Key(key) => key.client.holder(),
        }
    }

    /// The site after a step, or why there was none. What an account can do to turn a text into files and back has no route for a key, so whoever has one
    /// hears what they can do instead.
    pub(crate) fn stepped(&self, step: SiteStep) -> Result<(Change, Site), Problem> {
        let kept = |detail| Err(Problem::with_detail(ProblemKind::Conflict, detail));
        match (self, step) {
            (Self::Key(_), SiteStep::Refused(Refusal::Text)) => kept(
                "the site is a text and stays one: replace it as a whole at /api/v1/anonymous-site/text, or make another site for the files",
            ),
            (Self::Key(_), SiteStep::Refused(Refusal::Files)) => {
                kept("the site has files and takes no text: make another site for the text")
            }
            (_, step) => stepped(step, || self.unknown()),
        }
    }

    /// What decides which files the site can have.
    pub(crate) const fn class(&self) -> SiteClass {
        match self {
            Self::Account(..) => SiteClass::Account,
            Self::Key(_) => SiteClass::Anonymous,
        }
    }

    /// Whose limit an answer talks about.
    pub(crate) const fn all_sites(&self) -> &'static str {
        match self {
            Self::Account(..) => "all sites of this account",
            Self::Key(_) => "all sites on this server that were made without an account",
        }
    }

    /// What to do when that limit is reached.
    pub(crate) const fn how_to_make_room(&self) -> &'static str {
        match self {
            Self::Account(..) => {
                "To make room, drop a version that is not published, or delete a site"
            }
            Self::Key(_) => {
                "Try again when some of them are over, or log in: the sites of an account have room of their own"
            }
        }
    }

    pub(crate) fn admit_write(&self, state: &AppState) -> Result<(), Problem> {
        let (hosting, now) = (state.hosting(), state.now_millis());
        match self {
            Self::Account(host, _) => hosting.admit_write(host.user_id(), now),
            Self::Key(key) => hosting.strangers().admit_write(key.client, now),
        }
    }

    pub(crate) fn admit_file(&self, state: &AppState) -> Result<(), Problem> {
        let (hosting, steady) = (state.hosting(), state.steady_millis());
        match self {
            Self::Account(host, _) => hosting.admit_file(host.user_id(), steady),
            Self::Key(key) => hosting.strangers().admit_file(key.client, steady),
        }
    }

    pub(crate) fn count_entries(&self, state: &AppState, entries: u64) {
        let (hosting, steady) = (state.hosting(), state.steady_millis());
        match self {
            Self::Account(host, _) => hosting.count_entries(host.user_id(), steady, entries),
            Self::Key(key) => hosting
                .strangers()
                .count_entries(key.client, steady, entries),
        }
    }

    pub(crate) fn begin_upload(&self, hosting: &Hosting) -> Result<Held, Problem> {
        Ok(match self {
            Self::Account(host, _) => Held::Account {
                _place: hosting.begin_upload(host.user_id())?,
            },
            Self::Key(key) => Held::Stranger {
                _place: hosting.begin_stranger_upload(key.client)?,
            },
        })
    }

    pub(crate) fn begin_call(&self, hosting: &Hosting) -> Result<Held, Problem> {
        Ok(match self {
            Self::Account(host, _) => Held::Account {
                _place: hosting.begin_call(host.user_id())?,
            },
            Self::Key(key) => Held::Stranger {
                _place: hosting.begin_stranger_call(key.client)?,
            },
        })
    }
}
