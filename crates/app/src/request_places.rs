//! How many requests the app has at once, whose they are, and how slowly a JSON document may arrive (#541, ADR 0070).
//!
//! Strangers, accounts and the probes of the operator have places of their own, so none of them can keep another one waiting. A request has its place from the
//! moment in which it is allowed until the HTTP library has its answer. It takes an answer of one piece at once, whether the client reads it or not; one that is sent while it is
//! made (a copy, a text) keeps the place until its last piece. A client that does not take its answer is the matter of [`crate::connections`].
//!
//! **When the places are all taken, the request goes whose JSON body has been awaited for the longest**, among those of an account when it is the account that has no more. A request
//! that the server itself is at is never ended for another one, nor an upload, which has limits of its own.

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

/// How many requests there are at once.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RequestLimits {
    /// Of clients that are not logged in: those who want to log in are among them, and whoever has the edit link of a text.
    pub strangers: usize,
    /// Of accounts. Uploads, copies and texts are some of them, and have limits of their own that are much lower.
    pub accounts: usize,
    /// Of one account.
    pub per_account: usize,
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
            probes: 32,
            bodies: BodyPace {
                grace: Duration::from_secs(10),
                bytes_per_second: 1024,
            },
        }
    }
}

/// Whose request it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Who {
    /// Somebody who is not logged in, also with the edit link of a text: whoever has one must not take the places of its owner. Such a request
    /// is a text and never goes for another one, and few of them run at once (ADR 0069).
    Stranger,
    /// An account, with a session or an API token.
    Account(i64),
    /// Whoever asks how the app is.
    Probe,
}

#[derive(Debug, Default)]
struct Pool {
    taken: usize,
    /// Those whose body the server waits for.
    line: Line<Who>,
}

#[derive(Debug, Default)]
struct Table {
    strangers: Pool,
    accounts: Pool,
    probes: Pool,
    /// The requests of each account that has some.
    by_account: BTreeMap<i64, usize>,
}

impl Table {
    const fn pool(&mut self, who: Who) -> &mut Pool {
        match who {
            Who::Stranger => &mut self.strangers,
            Who::Account(_) => &mut self.accounts,
            Who::Probe => &mut self.probes,
        }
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

    /// A place, for which another request goes when all are taken.
    ///
    /// # Errors
    ///
    /// 429 when nobody can go: none of the account when it has enough of them, or none at all.
    pub(crate) fn begin(self: &Arc<Self>, who: Who) -> Result<Arc<RequestPlace>, Problem> {
        let most = match who {
            Who::Stranger => self.limits.strangers,
            Who::Account(_) => self.limits.accounts,
            Who::Probe => self.limits.probes,
        };
        let mut table = self.table();
        let own = match who {
            Who::Account(id) => table.by_account.get(&id).copied().unwrap_or_default(),
            Who::Stranger | Who::Probe => 0,
        };
        let pool = table.pool(who);
        // Those that were sent away count until they are gone, and each made room for one. So one is enough when the account and the server are full.
        let account_full = own >= self.limits.per_account;
        let full = account_full || pool.taken >= most;
        if full
            && !pool
                .line
                .send_first_away(|other| !account_full || *other == who)
        {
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
        pool.taken = pool.taken.saturating_add(1);
        if let Who::Account(id) = who {
            let _before = table.by_account.insert(id, own.saturating_add(1));
        }
        drop(table);
        if full {
            self.turned_away.note(Reason::PlaceNeeded);
        }
        Ok(Arc::new(RequestPlace {
            requests: Arc::clone(self),
            who,
            turn: Mutex::default(),
        }))
    }
}

/// See [`Requests::begin`].
#[derive(Debug)]
pub(crate) struct RequestPlace {
    requests: Arc<Requests>,
    who: Who,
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
        let pool = table.pool(self.who);
        pool.taken = pool.taken.saturating_sub(1);
        if let Who::Account(id) = self.who {
            let left = table
                .by_account
                .get(&id)
                .map_or(0, |own| own.saturating_sub(1));
            let _before = if left == 0 {
                table.by_account.remove(&id)
            } else {
                table.by_account.insert(id, left)
            };
        }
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
