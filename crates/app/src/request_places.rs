//! How many requests the app has at once, whose they are, and how slowly a JSON document may arrive (#541, ADR 0070).
//!
//! Strangers, accounts and the probes of the operator have places of their own, so none of them can keep another one waiting. A request has its place from the
//! moment in which it is allowed until the HTTP library has its answer. It takes an answer of one piece at once, whether the client reads it or not; one that is sent while it is
//! made (a copy, a text) keeps the place until its last piece. A client that does not take its answer is the matter of [`crate::connections`].
//!
//! **When the places are all taken, the request goes whose JSON body has been awaited for the longest**, among those of an account when it is the account that has no more. A request
//! that the server itself is at is never ended for another one, nor an upload, which has limits of its own.
//!
//! **Somebody with a stolen session or token is not to keep the owner out**, who is logged in on another one. So whichever of them has a large part of the
//! places of the account makes room itself, and a few places are kept for the requests that end a session, a token or an edit link.

use std::collections::BTreeMap;
use std::error::Error;
use std::fmt;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::task::{Context, Poll};
use std::time::Duration;

use axum::body::{Body, Bytes, HttpBody};
use axum::extract::Request;
use axum::response::Response;
use hyper::body::{Frame, SizeHint};
use tokio::sync::Notify;
use tokio::sync::futures::OwnedNotified;
use tokio::time::{Instant, Sleep, sleep};

use crate::problem::Problem;
use crate::turned_away::{Reason, TurnedAway};
use crate::waiting::{Line, Turn, keeping};

/// How slowly a JSON document may arrive.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BodyPace {
    /// How long the server waits for it whatever comes.
    pub grace: Duration,
    /// For so many bytes that are here it waits a second more.
    pub bytes_per_second: u64,
}

/// Places on top of all others, for requests that sign out or withdraw something ([`crate::access::Endpoints::revoke`]) and nothing else. Such a request
/// takes one when it finds no other place. They have no body, so nobody holds one for longer than the server needs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeptPlaces {
    /// For all accounts together.
    pub all: usize,
    /// For one account.
    pub per_account: usize,
    /// For one session or token: fewer than for the account, so that one of them cannot take them all.
    pub per_sender: usize,
}

/// How many requests there are at once.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RequestLimits {
    /// Of clients that are not logged in: those who want to log in are among them, and whoever has the edit link of a text.
    pub strangers: usize,
    /// Of accounts. Uploads, copies and texts are some of them, and have limits of their own that are much lower.
    pub accounts: usize,
    /// Of one account.
    pub per_account: usize,
    /// For ending sessions, tokens and edit links when an account has no other place.
    pub kept: KeptPlaces,
    /// For the health, the readiness and the metrics.
    pub probes: usize,
    /// How slowly a JSON document may arrive.
    pub bodies: BodyPace,
}

/// Together they are fewer than the connections ([`crate::connections::ConnectionLimits`]), so there is always one that can go.
impl Default for RequestLimits {
    fn default() -> Self {
        Self {
            strangers: 192,
            accounts: 256,
            per_account: 64,
            kept: KeptPlaces {
                all: 16,
                per_account: 4,
                per_sender: 1,
            },
            probes: 32,
            bodies: BodyPace {
                grace: Duration::from_secs(10),
                bytes_per_second: 1024,
            },
        }
    }
}

/// A session or token that has this part of the places of its account, or more, makes room itself.
const LARGE_PART: usize = 4;

/// With what an account shows who it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Credential {
    /// The session with this number.
    Session(i64),
    /// The API token with this number.
    Token(i64),
}

/// A session or a token of an account.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Sender {
    pub(crate) user_id: i64,
    pub(crate) credential: Credential,
}

/// Whose request it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Who {
    /// Somebody who is not logged in, also with the edit link of a text: whoever has one must not take the places of its owner. Such a request
    /// is a text and never goes for another one, and few of them run at once (ADR 0069).
    Stranger,
    /// An account, with a session or an API token.
    Account(Sender),
    /// Whoever asks how the app is.
    Probe,
}

#[derive(Debug, Default)]
struct Pool {
    taken: usize,
    /// Those whose body the server waits for.
    line: Line<Who>,
}

/// How many requests the accounts have, by session and token. Whoever has none is not in it.
#[derive(Debug, Default)]
struct Shares(BTreeMap<i64, BTreeMap<Credential, usize>>);

impl Shares {
    fn of_account(&self, user_id: i64) -> usize {
        self.0
            .get(&user_id)
            .map_or(0, |senders| senders.values().sum())
    }

    fn of(&self, sender: Sender) -> usize {
        self.0
            .get(&sender.user_id)
            .and_then(|senders| senders.get(&sender.credential))
            .copied()
            .unwrap_or_default()
    }

    fn all(&self) -> usize {
        self.0.values().flat_map(BTreeMap::values).sum()
    }

    fn begins(&mut self, sender: Sender) {
        let senders = self.0.entry(sender.user_id).or_default();
        let count = senders.entry(sender.credential).or_default();
        *count = count.saturating_add(1);
    }

    fn ends(&mut self, sender: Sender) {
        if let Some(senders) = self.0.get_mut(&sender.user_id) {
            senders.retain(|credential, count| {
                if *credential == sender.credential {
                    *count = count.saturating_sub(1);
                }
                *count > 0
            });
            if senders.is_empty() {
                let _none = self.0.remove(&sender.user_id);
            }
        }
    }
}

#[derive(Debug, Default)]
struct Table {
    strangers: Pool,
    accounts: Pool,
    probes: Pool,
    /// What of the pool of accounts belongs to whom.
    shares: Shares,
    /// Those in the places for ending something ([`KeptPlaces`]).
    kept: Shares,
}

impl Table {
    const fn pool(&mut self, who: Who) -> &mut Pool {
        match who {
            Who::Stranger => &mut self.strangers,
            Who::Account(_) => &mut self.accounts,
            Who::Probe => &mut self.probes,
        }
    }

    /// Ends the wait for one body of the account, which has no more places, so that `sender` gets one; `false`: nobody can go.
    ///
    /// Whoever has a large part of the places already makes room itself, or somebody who has even more. So a flood out of one session ends its own
    /// requests and none of another session. For everybody else it is a body of another session or token, rather of
    /// one with a large part, and then of one that has as many places as itself: whoever has the fewest needs them the most.
    fn make_room_in_account(&mut self, sender: Sender, per_account: usize) -> bool {
        let own = self.shares.of(sender);
        let (shares, line) = (&self.shares, &mut self.accounts.line);
        let same = |other: &Who| *other == Who::Account(sender);
        let others = |at_least: usize| {
            move |other: &Who| match other {
                Who::Account(other) => {
                    other.user_id == sender.user_id
                        && *other != sender
                        && shares.of(*other) >= at_least
                }
                Who::Stranger | Who::Probe => false,
            }
        };
        let large = per_account.div_ceil(LARGE_PART);
        if own >= large {
            line.send_first_away(same) || line.send_first_away(others(own.saturating_add(1)))
        } else {
            line.send_first_away(others(own.max(large)))
                || line.send_first_away(others(own))
                || line.send_first_away(others(0))
                || line.send_first_away(same)
        }
    }

    /// Takes one of the places for ending something, if one is left for `who`.
    fn takes_kept(&mut self, who: Who, limits: KeptPlaces) -> bool {
        let Who::Account(sender) = who else {
            return false;
        };
        let free = self.kept.all() < limits.all
            && self.kept.of_account(sender.user_id) < limits.per_account
            && self.kept.of(sender) < limits.per_sender;
        if free {
            self.kept.begins(sender);
        }
        free
    }
}

/// The requests that run.
#[derive(Debug)]
pub(crate) struct Requests {
    limits: RequestLimits,
    table: Mutex<Table>,
    turned_away: Arc<TurnedAway>,
}

impl Requests {
    pub(crate) fn new(limits: RequestLimits, turned_away: Arc<TurnedAway>) -> Arc<Self> {
        Arc::new(Self {
            limits,
            table: Mutex::default(),
            turned_away,
        })
    }

    fn table(&self) -> MutexGuard<'_, Table> {
        // Plain numbers; a panic elsewhere cannot leave them half written.
        self.table.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// A place, for which another request goes when all are taken. With `revokes` it is one that ends a session, a token or an edit link, and can
    /// have one of [`KeptPlaces`].
    ///
    /// # Errors
    ///
    /// 429 when nobody can go: none of the account when it has enough of them, or none at all.
    pub(crate) fn begin(
        self: &Arc<Self>,
        who: Who,
        revokes: bool,
    ) -> Result<Arc<RequestPlace>, Problem> {
        let most = match who {
            Who::Stranger => self.limits.strangers,
            Who::Account(_) => self.limits.accounts,
            Who::Probe => self.limits.probes,
        };
        let mut table = self.table();
        let own = match who {
            Who::Account(sender) => table.shares.of_account(sender.user_id),
            Who::Stranger | Who::Probe => 0,
        };
        // Those that were sent away count until they are gone, and each made room for one. So one is enough when the account and the server are full.
        let most_own = self.limits.per_account;
        let full = table.pool(who).taken >= most;
        let (account_full, has_room) = match who {
            Who::Account(sender) if own >= most_own => {
                (true, table.make_room_in_account(sender, most_own))
            }
            _ => (
                false,
                !full || table.pool(who).line.send_first_away(|_other| true),
            ),
        };
        if !has_room {
            if revokes && table.takes_kept(who, self.limits.kept) {
                drop(table);
                return Ok(self.place(who, true));
            }
            drop(table);
            return Err(if account_full {
                self.turned_away.note(Reason::AccountFull);
                Problem::places(&format!(
                    "{own} requests of this account are running, and no more can at once"
                ))
            } else {
                self.turned_away.note(Reason::NoPlace);
                Problem::places("as many requests are running as the server takes at once")
            });
        }
        let pool = table.pool(who);
        pool.taken = pool.taken.saturating_add(1);
        if let Who::Account(sender) = who {
            table.shares.begins(sender);
        }
        drop(table);
        if full || account_full {
            self.turned_away.note(Reason::PlaceNeeded);
        }
        Ok(self.place(who, false))
    }

    fn place(self: &Arc<Self>, who: Who, kept: bool) -> Arc<RequestPlace> {
        Arc::new(RequestPlace {
            requests: Arc::clone(self),
            who,
            kept,
            turn: Mutex::default(),
        })
    }
}

/// See [`Requests::begin`].
#[derive(Debug)]
pub(crate) struct RequestPlace {
    requests: Arc<Requests>,
    who: Who,
    /// Whether it is one of [`KeptPlaces`].
    kept: bool,
    turn: Mutex<Option<Turn>>,
}

impl RequestPlace {
    /// The turn of this place in its line. Always locked before the table.
    fn turn(&self) -> MutexGuard<'_, Option<Turn>> {
        self.turn.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The server begins to wait for the client. Whoever needs the place uses `signal`.
    fn waits(&self, signal: &Arc<Notify>) {
        let mut turn = self.turn();
        if turn.is_none() {
            let mut table = self.requests.table();
            *turn = Some(table.pool(self.who).line.join(self.who, Arc::clone(signal)));
        }
    }

    /// It does not wait any more.
    fn goes_on(&self) {
        if let Some(turn) = self.turn().take() {
            let _stays = self.requests.table().pool(self.who).line.leave(turn);
        }
    }

    /// The request, whose body has to arrive as fast as [`BodyPace`] says.
    pub(crate) fn receive(self: &Arc<Self>, request: Request) -> Request {
        request.map(|body| Body::new(Arriving::new(body, Arc::clone(self))))
    }

    /// The answer, which keeps the place until the HTTP library has all of it.
    pub(crate) fn answer(self: Arc<Self>, response: Response) -> Response {
        // Whatever is left of the body does not matter now, and nothing would be won by ending this one.
        self.goes_on();
        response.map(|body| keeping(body, self))
    }
}

impl Drop for RequestPlace {
    fn drop(&mut self) {
        self.goes_on();
        let mut table = self.requests.table();
        match self.who {
            Who::Account(sender) if self.kept => {
                table.kept.ends(sender);
                return;
            }
            Who::Account(sender) => table.shares.ends(sender),
            Who::Stranger | Who::Probe => {}
        }
        let pool = table.pool(self.who);
        pool.taken = pool.taken.saturating_sub(1);
    }
}

/// Why the server did not wait for the rest of a body.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum NotAwaited {
    /// It came more slowly than [`BodyPace`] says.
    TooSlow,
    /// Another request needed the place.
    PlaceNeeded,
}

impl fmt::Display for NotAwaited {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::TooSlow => "the body came too slowly",
            Self::PlaceNeeded => {
                "the server needed the place of this request for another one before the body was here"
            }
        })
    }
}

impl Error for NotAwaited {}

/// A JSON document on its way in.
struct Arriving {
    body: Body,
    place: Arc<RequestPlace>,
    pace: BodyPace,
    received: u64,
    /// How long the client has let us wait in all.
    waited: Duration,
    waiting_since: Option<Instant>,
    end: Pin<Box<Sleep>>,
    signal: Arc<Notify>,
    sent_away: Pin<Box<OwnedNotified>>,
}

impl Arriving {
    fn new(body: Body, place: Arc<RequestPlace>) -> Self {
        let signal = Arc::<Notify>::default();
        Self {
            body,
            pace: place.requests.limits.bodies,
            place,
            received: 0,
            waited: Duration::ZERO,
            waiting_since: None,
            end: Box::pin(sleep(Duration::ZERO)),
            sent_away: Box::pin(Arc::clone(&signal).notified_owned()),
            signal,
        }
    }

    /// How long the server waits from now on.
    fn left(&self) -> Duration {
        let fair = self.received.checked_div(self.pace.bytes_per_second);
        self.pace
            .grace
            .saturating_add(Duration::from_secs(fair.unwrap_or_default()))
            .saturating_sub(self.waited)
    }

    /// Nothing is here at the moment.
    fn wait(&mut self, cx: &mut Context<'_>) -> Poll<NotAwaited> {
        // One turn for the whole body: with a new one for each piece, whoever sends a byte now and then would never be the first.
        self.place.waits(&self.signal);
        if self.waiting_since.is_none() {
            self.waiting_since = Some(Instant::now());
            let left = self.left();
            self.end.set(sleep(left));
        }
        if self.sent_away.as_mut().poll(cx).is_ready() {
            return Poll::Ready(NotAwaited::PlaceNeeded);
        }
        self.end.as_mut().poll(cx).map(|()| {
            self.place.requests.turned_away.note(Reason::BodyTooSlow);
            NotAwaited::TooSlow
        })
    }
}

impl HttpBody for Arriving {
    type Data = Bytes;
    type Error = axum::BoxError;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, axum::BoxError>>> {
        let Poll::Ready(frame) = Pin::new(&mut self.body).poll_frame(cx) else {
            return self.wait(cx).map(|why| Some(Err(why.into())));
        };
        if let Some(since) = self.waiting_since.take() {
            self.waited = self.waited.saturating_add(since.elapsed());
        }
        let Some(Ok(frame)) = frame else {
            // All of it is here, or nothing more will come.
            self.place.goes_on();
            return Poll::Ready(frame.map(|broken| broken.map_err(Into::into)));
        };
        let length = frame.data_ref().map_or(0, Bytes::len);
        let length = u64::try_from(length).unwrap_or(u64::MAX);
        self.received = self.received.saturating_add(length);
        Poll::Ready(Some(Ok(frame)))
    }

    fn is_end_stream(&self) -> bool {
        self.body.is_end_stream()
    }

    fn size_hint(&self) -> SizeHint {
        self.body.size_hint()
    }
}

#[cfg(test)]
#[path = "request_places_tests.rs"]
mod tests;
