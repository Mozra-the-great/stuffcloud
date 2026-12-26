//! The connections of the app and how long it waits for one (#541, ADR 0070).
//!
//! `axum::serve` takes as many as come and waits for each for as long as it takes. Here there is a largest number of them, and a client has a
//! limited time for the head of a request, for the pause between two requests, and to take an answer.
//!
//! **When all connections are taken, the one goes that has been without a request for the longest**: one that says nothing, has sent half a head or is kept
//! for the next request. A connection with a request never goes for another one. **A request is over here when the HTTP library has taken all of its answer**, and it takes one
//! of one piece at once. So a connection whose client is still taking such an answer is one that can go; one whose answer is sent while it is made (a copy, a text) is not. Whoever opens connections and says nothing cannot keep the others out, wherever it comes from; behind a reverse proxy all of
//! them have the same address anyway.
//!
//! **How slowly a client takes its answers counts for each answer.** Behind a proxy one connection has the requests of many people, and nobody pays for the one before. It
//! begins anew with a request that comes when everything before is sent: whoever sends the next requests without taking the answer wins no time.
//!
//! How long a request may take is not the matter of this file.

use std::convert::Infallible;
use std::future::{Future, pending};
use std::io;
use std::net::SocketAddr;
use std::pin::{Pin, pin};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::task::{Context, Poll, ready};
use std::time::Duration;

use axum::Router;
use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::Request;
use hyper::body::Incoming;
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper_util::rt::TokioIo;
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::net::TcpListener;
use tokio::sync::{Notify, watch};
use tokio::task::JoinSet;
use tokio::time::{Instant, Sleep, sleep};
use tower::ServiceExt as _;

use crate::hosting::Patience;
use crate::metrics::Metrics;
use crate::sampler::LogSampler;
use crate::turned_away::{Reason, TurnedAway};
use crate::waiting::{Line, Turn, keeping};

/// What the app puts up with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ConnectionLimits {
    /// Connections at once.
    pub connections: usize,
    /// Time for the head of a request: from its first byte, and for the first one from the beginning of the connection.
    pub head_time: Duration,
    /// Time between two requests. Longer than the proxy in front keeps a connection (Caddy: two minutes), so it is the proxy that ends it: otherwise it could
    /// send a request at the moment in which the app hangs up.
    pub idle_time: Duration,
    /// Bytes of a head.
    pub head_bytes: usize,
    /// How slowly a client may take its answers. Looser than what a copy of an account or a text has besides.
    pub answers: Patience,
    /// Time for what still runs after the signal to stop. Less than the ten seconds after which `docker stop` kills.
    pub stop_time: Duration,
}

impl Default for ConnectionLimits {
    fn default() -> Self {
        Self {
            connections: 512,
            head_time: Duration::from_secs(10),
            idle_time: Duration::from_secs(150),
            head_bytes: 64 * 1024,
            answers: Patience {
                stalled: Duration::from_secs(30),
                grace: Duration::from_mins(5),
                bytes_per_second: 8 * 1024,
            },
            stop_time: Duration::from_secs(8),
        }
    }
}

/// The pause after a connection could not be taken, for example because there are no file handles left.
const ACCEPT_PAUSE: Duration = Duration::from_millis(100);

/// At most one log line in this time about that.
const LOG_INTERVAL: Duration = Duration::from_mins(1);

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    // Plain numbers; a panic elsewhere cannot leave them half written.
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[derive(Debug, Default)]
struct Table {
    open: usize,
    /// Those without a request.
    line: Line<()>,
}

/// The open connections.
#[derive(Debug)]
pub struct Connections {
    limits: ConnectionLimits,
    table: Mutex<Table>,
    turned_away: Arc<TurnedAway>,
}

/// Where a connection is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    /// Before its first request.
    First,
    /// Between two requests. The client may still be taking the last answer.
    Idle,
    /// A part of the next head is here.
    Head,
    /// A request is here, and the HTTP library does not have all of its answer.
    Busy,
    /// Another one needs the connection.
    SentAway,
}

#[derive(Debug)]
struct Standing {
    phase: Phase,
    since: Instant,
    turn: Option<Turn>,
    /// Not all of the answers so far is sent.
    unsent: bool,
    /// What is sent next belongs to another answer than what was sent before.
    next_answer: bool,
}

/// One of them, until it is dropped.
#[derive(Debug)]
struct Connection {
    connections: Arc<Connections>,
    signal: Arc<Notify>,
    /// A request is over, so it has to listen again: hyper does so by itself only when something arrives.
    listens: Notify,
    standing: Mutex<Standing>,
}

/// The request of a connection, until the HTTP library has its answer.
#[derive(Debug)]
struct Answering(Arc<Connection>);

impl Drop for Answering {
    fn drop(&mut self) {
        let _sent_away = self.0.enter(Phase::Idle);
        self.0.listens.notify_one();
    }
}

impl Connections {
    /// None yet.
    #[must_use]
    pub fn new(limits: ConnectionLimits, metrics: &Metrics) -> Arc<Self> {
        Arc::new(Self {
            limits,
            table: Mutex::default(),
            turned_away: Arc::clone(metrics.turned_away()),
        })
    }

    /// One more, for which another one goes when all are taken. `None`: all of them have a request.
    fn open(self: &Arc<Self>) -> Option<Arc<Connection>> {
        let signal = Arc::<Notify>::default();
        let mut table = lock(&self.table);
        // Those that were sent away count until they are gone, and each made room for one.
        let full = table.open >= self.limits.connections;
        if full && !table.line.send_first_away(|()| true) {
            drop(table);
            self.turned_away.note(Reason::NoConnection);
            return None;
        }
        table.open = table.open.saturating_add(1);
        let turn = table.line.join((), Arc::clone(&signal));
        drop(table);
        if full {
            self.turned_away.note(Reason::ConnectionNeeded);
        }
        let _open = self.turned_away.connections().inc();
        Some(Arc::new(Connection {
            connections: Arc::clone(self),
            signal,
            listens: Notify::new(),
            standing: Mutex::new(Standing {
                phase: Phase::First,
                since: Instant::now(),
                turn: Some(turn),
                unsent: false,
                next_answer: false,
            }),
        }))
    }
}

impl Connection {
    /// Goes on to `phase`; `false`: it has to go.
    fn enter(&self, phase: Phase) -> bool {
        let mut standing = lock(&self.standing);
        let mut table = lock(&self.connections.table);
        let stays = standing
            .turn
            .take()
            .is_none_or(|turn| table.line.leave(turn));
        if !stays {
            standing.phase = Phase::SentAway;
        }
        if standing.phase == Phase::SentAway {
            return false;
        }
        if phase == Phase::Busy {
            standing.next_answer = !standing.unsent;
        } else {
            standing.turn = Some(table.line.join((), Arc::clone(&self.signal)));
        }
        standing.phase = phase;
        standing.since = Instant::now();
        true
    }

    /// Something arrived.
    fn heard(&self) {
        let idle = lock(&self.standing).phase == Phase::Idle;
        if idle {
            let _stays = self.enter(Phase::Head);
        }
    }

    /// The client took more of an answer. The pause between two requests begins when it has the last of it.
    fn took(&self) {
        let mut standing = lock(&self.standing);
        if standing.phase == Phase::Idle {
            standing.since = Instant::now();
        }
    }

    /// Something of an answer is about to be sent. `true`: it is the first of an answer, and nothing of the one before is left.
    fn sends(&self) -> bool {
        let mut standing = lock(&self.standing);
        standing.unsent = true;
        std::mem::take(&mut standing.next_answer)
    }

    /// The system has all that there was to send.
    fn sent_all(&self) {
        lock(&self.standing).unsent = false;
    }

    /// Until when the next bytes have to be here, and whether it is a head that is late then. `None`: that is the matter of the request.
    fn deadline(&self) -> Option<(Instant, bool)> {
        let limits = &self.connections.limits;
        let standing = lock(&self.standing);
        let (time, late) = match standing.phase {
            Phase::First | Phase::Head => (limits.head_time, true),
            Phase::Idle => (limits.idle_time, false),
            Phase::Busy | Phase::SentAway => return None,
        };
        // Without an end that can be counted there is none.
        standing.since.checked_add(time).map(|end| (end, late))
    }

    fn had_no_request(&self) -> bool {
        lock(&self.standing).phase == Phase::First
    }
}

impl Drop for Connection {
    fn drop(&mut self) {
        let turn = lock(&self.standing).turn.take();
        let mut table = lock(&self.connections.table);
        let _was_there = turn.is_some_and(|turn| table.line.leave(turn));
        table.open = table.open.saturating_sub(1);
        drop(table);
        let _open = self.connections.turned_away.connections().dec();
    }
}

/// The two ways of a connection, with an end to the waiting.
struct Watched<S> {
    stream: S,
    connection: Arc<Connection>,
    /// Ends the wait for the next bytes.
    listening: Pin<Box<Sleep>>,
    /// Ends the wait for a client that takes nothing.
    stalled: Pin<Box<Sleep>>,
    blocked_since: Option<Instant>,
    /// How long the client has let us wait with this answer, and how much of it it took.
    waited: Duration,
    taken: u64,
}

impl<S> Watched<S> {
    fn new(stream: S, connection: Arc<Connection>) -> Self {
        Self {
            stream,
            connection,
            listening: Box::pin(sleep(Duration::ZERO)),
            stalled: Box::pin(sleep(Duration::ZERO)),
            blocked_since: None,
            waited: Duration::ZERO,
            taken: 0,
        }
    }

    fn give_up(&self, reason: Reason) -> io::Error {
        self.connection.connections.turned_away.note(reason);
        io::ErrorKind::TimedOut.into()
    }

    /// What became of an attempt to send something.
    fn sent(
        &mut self,
        cx: &mut Context<'_>,
        sent: Poll<io::Result<usize>>,
    ) -> Poll<io::Result<usize>> {
        let patience = self.connection.connections.limits.answers;
        if self.connection.sends() {
            (self.waited, self.taken) = (Duration::ZERO, 0);
        }
        let Poll::Ready(sent) = sent else {
            if self.blocked_since.is_none() {
                self.blocked_since = Some(Instant::now());
                self.stalled.set(sleep(patience.stalled));
            }
            ready!(self.stalled.as_mut().poll(cx));
            return Poll::Ready(Err(self.give_up(Reason::AnswerTooSlow)));
        };
        if let Some(since) = self.blocked_since.take() {
            self.waited = self.waited.saturating_add(since.elapsed());
            self.connection.took();
        }
        if let Ok(length) = &sent {
            let length = u64::try_from(*length).unwrap_or(u64::MAX);
            self.taken = self.taken.saturating_add(length);
            if patience.too_slow(self.waited, self.taken) {
                return Poll::Ready(Err(self.give_up(Reason::AnswerTooSlow)));
            }
        }
        Poll::Ready(sent)
    }
}

impl<S: AsyncRead + Unpin> AsyncRead for Watched<S> {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buffer: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let before = buffer.filled().len();
        if let Poll::Ready(read) = Pin::new(&mut self.stream).poll_read(cx, buffer) {
            if buffer.filled().len() > before {
                self.connection.heard();
            }
            return Poll::Ready(read);
        }
        let Some((deadline, late)) = self.connection.deadline() else {
            return Poll::Pending;
        };
        self.listening.as_mut().reset(deadline);
        ready!(self.listening.as_mut().poll(cx));
        Poll::Ready(Err(if late {
            self.give_up(Reason::HeadTooSlow)
        } else {
            io::ErrorKind::TimedOut.into()
        }))
    }
}

impl<S: AsyncWrite + Unpin> AsyncWrite for Watched<S> {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        bytes: &[u8],
    ) -> Poll<io::Result<usize>> {
        let sent = Pin::new(&mut self.stream).poll_write(cx, bytes);
        self.sent(cx, sent)
    }

    fn poll_write_vectored(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        pieces: &[io::IoSlice<'_>],
    ) -> Poll<io::Result<usize>> {
        let sent = Pin::new(&mut self.stream).poll_write_vectored(cx, pieces);
        self.sent(cx, sent)
    }

    fn is_write_vectored(&self) -> bool {
        self.stream.is_write_vectored()
    }

    // A socket keeps nothing back, and its end waits for nobody. The HTTP library comes here when it has nothing left to write.
    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        self.connection.sent_all();
        Pin::new(&mut self.stream).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_shutdown(cx)
    }
}

/// Answers the requests of one connection.
async fn converse<S>(
    stream: S,
    peer: SocketAddr,
    router: Router,
    connection: Arc<Connection>,
    mut stopping: watch::Receiver<bool>,
) where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let respond = service_fn(|request: Request<Incoming>| {
        let router = router.clone();
        let connection = Arc::clone(&connection);
        async move {
            if !connection.enter(Phase::Busy) {
                // The signal is on its way, and nothing of this request may be done.
                return pending().await;
            }
            let answering = Answering(connection);
            let mut request = request.map(Body::new);
            let _none = request.extensions_mut().insert(ConnectInfo(peer));
            let response = router.oneshot(request).await?;
            Ok::<_, Infallible>(response.map(|body| keeping(body, answering)))
        }
    });
    let watched = Watched::new(stream, Arc::clone(&connection));
    let mut talk = pin!(
        http1::Builder::new()
            .max_header_size(connection.connections.limits.head_bytes)
            .serve_connection(TokioIo::new(watched), respond)
    );
    let mut stops = false;
    loop {
        tokio::select! {
            biased;
            () = connection.signal.notified() => return,
            _changed = stopping.changed(), if !stops => {
                stops = true;
                // hyper would wait for a first head.
                if connection.had_no_request() {
                    return;
                }
                talk.as_mut().graceful_shutdown();
            }
            () = connection.listens.notified() => {}
            // Whatever went wrong is the business of the other end; there is nobody to tell.
            _ended = talk.as_mut() => return,
        }
    }
}

/// Serves `router` on `listener` until `shutdown` completes, then lets the requests that run finish, for a limited time.
pub async fn serve<F>(
    listener: TcpListener,
    router: Router,
    connections: Arc<Connections>,
    shutdown: F,
) where
    F: Future<Output = ()> + Send,
{
    let mut talks = JoinSet::new();
    let (stop, stopping) = watch::channel(false);
    let failures = LogSampler::new(LOG_INTERVAL);
    let mut shutdown = pin!(shutdown);
    loop {
        let accepted = tokio::select! {
            () = shutdown.as_mut() => break,
            Some(_ended) = talks.join_next() => continue,
            accepted = listener.accept() => accepted,
        };
        match accepted {
            Ok((stream, peer)) => {
                // Without a place the stream is dropped, which closes it.
                if let Some(connection) = connections.open() {
                    let talk = converse(stream, peer, router.clone(), connection, stopping.clone());
                    let _task = talks.spawn(talk);
                }
            }
            Err(error) => {
                if let Some(suppressed) = failures.admit() {
                    tracing::warn!(target: "stuffcloud::server", %error, suppressed, "cannot take a connection");
                }
                sleep(ACCEPT_PAUSE).await;
            }
        }
    }
    drop(listener);
    let _before = stop.send_replace(true);
    let all = async { while talks.join_next().await.is_some() {} };
    if tokio::time::timeout(connections.limits.stop_time, all)
        .await
        .is_err()
    {
        tracing::warn!(target: "stuffcloud::server", connections = talks.len(), "stopped before every request was done");
        talks.shutdown().await;
    }
}

#[cfg(test)]
#[path = "connections_tests.rs"]
mod tests;
