use std::time::Instant as Clock;

use axum::routing::{get, post};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::TcpStream;
use tokio::sync::oneshot;
use tokio::task::JoinHandle;

use super::*;

/// Longer than any test takes.
const NEVER: Duration = Duration::from_hours(1);
/// When a test gives up. Nothing that works comes near it.
const LIMIT: Duration = Duration::from_secs(30);
const SHORT: Duration = Duration::from_millis(200);
const GET: &str = "GET /quick HTTP/1.1\r\nHost: app.example.com\r\n\r\n";
const HALF: &str = "GET /quick HTTP/1.1\r\nHost: app.exam";
/// More than the buffers of both ends of a socket take.
const LARGE: usize = 32 * 1024 * 1024;

fn patient() -> ConnectionLimits {
    ConnectionLimits {
        head_time: NEVER,
        idle_time: NEVER,
        answers: Patience {
            stalled: NEVER,
            grace: NEVER,
            bytes_per_second: 1,
        },
        stop_time: NEVER,
        ..ConnectionLimits::default()
    }
}

/// So many pieces of 64 KiB, each made when the one before is gone.
struct Pieces(usize);

impl futures_core::Stream for Pieces {
    type Item = Result<Vec<u8>, Infallible>;

    fn poll_next(mut self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        let left = self.0.checked_sub(1);
        self.0 = left.unwrap_or_default();
        Poll::Ready(left.map(|_| Ok(vec![b'a'; 64 * 1024])))
    }
}

struct Server {
    address: SocketAddr,
    turned_away: Arc<TurnedAway>,
    /// Lets one request to `/wait` go on.
    go_on: Arc<Notify>,
    /// Told when a request to `/wait` is there.
    arrived: Arc<Notify>,
    stop: Option<oneshot::Sender<()>>,
    ended: JoinHandle<()>,
}

impl Server {
    async fn start(limits: ConnectionLimits) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let (go_on, arrived) = (Arc::<Notify>::default(), Arc::<Notify>::default());
        let wait = {
            let (go_on, arrived) = (Arc::clone(&go_on), Arc::clone(&arrived));
            move || async move {
                arrived.notify_one();
                go_on.notified().await;
                "waited"
            }
        };
        let router = Router::new()
            .route("/quick", get(async || "quick"))
            .route("/wait", get(wait))
            .route("/large", get(async || vec![b'a'; LARGE]))
            .route(
                "/pieces",
                get(async || Body::from_stream(Pieces(LARGE / (64 * 1024)))),
            )
            .route("/length", post(async |body: String| body.len().to_string()));
        let metrics = Metrics::new();
        let connections = Connections::new(limits, &metrics);
        let (stop, stopped) = oneshot::channel::<()>();
        let ended = tokio::spawn(serve(listener, router, connections, async {
            let _told = stopped.await;
        }));
        Self {
            address,
            turned_away: Arc::clone(metrics.turned_away()),
            go_on,
            arrived,
            stop: Some(stop),
            ended,
        }
    }

    async fn client(&self) -> Client {
        Client(TcpStream::connect(self.address).await.unwrap())
    }

    /// A client whose request to `/wait` the server is working on.
    async fn works_for_a_client(&self) -> Client {
        let mut client = self.client().await;
        client.send("GET /wait HTTP/1.1\r\nHost: a\r\n\r\n").await;
        let arrived = tokio::time::timeout(LIMIT, self.arrived.notified()).await;
        assert!(arrived.is_ok(), "the request never arrived");
        client
    }

    /// Waits until so many connections are open. A client is connected before the server has taken it.
    async fn open(&self, count: i64) {
        let began = Clock::now();
        while self.turned_away.connections().get() != count {
            assert!(began.elapsed() < LIMIT, "{count} connections");
            sleep(Duration::from_millis(5)).await;
        }
    }

    async fn counted(&self, reason: Reason, times: u64) {
        let began = Clock::now();
        while self.turned_away.count(reason) != times {
            assert!(began.elapsed() < LIMIT, "{reason:?}, {times} times");
            sleep(Duration::from_millis(5)).await;
        }
    }

    fn nobody_was_turned_away(&self) {
        for reason in Reason::ALL {
            assert_eq!(self.turned_away.count(reason), 0, "{reason:?}");
        }
    }

    fn stop(&mut self) {
        self.stop.take().unwrap().send(()).unwrap();
    }

    async fn ends(self) {
        tokio::time::timeout(LIMIT, self.ended)
            .await
            .unwrap()
            .unwrap();
    }
}

struct Client(TcpStream);

impl Client {
    async fn send(&mut self, text: &str) {
        self.tries_to_send(text).await.unwrap();
    }

    /// The same when the server may have hung up.
    async fn tries_to_send(&mut self, text: &str) -> io::Result<()> {
        tokio::time::timeout(LIMIT, self.0.write_all(text.as_bytes()))
            .await
            .expect("the server takes what is sent")
    }

    /// Takes what there is of an answer, as much as fits into `piece`.
    async fn takes(&mut self, piece: &mut [u8]) -> io::Result<usize> {
        tokio::time::timeout(LIMIT, self.0.read(piece))
            .await
            .expect("the server says something or hangs up")
    }

    /// The next answer: its head and as much of the body as `Content-Length` says.
    async fn answer(&mut self) -> String {
        let mut answer = Vec::new();
        let read = async {
            while !answer.ends_with(b"\r\n\r\n") {
                answer.push(self.0.read_u8().await.unwrap());
            }
            let head = String::from_utf8(answer).unwrap().to_lowercase();
            let length = head
                .lines()
                .find_map(|line| line.strip_prefix("content-length: "))
                .unwrap();
            let mut body = vec![0; length.parse().unwrap()];
            let _length = self.0.read_exact(&mut body).await.unwrap();
            format!("{head}{}", String::from_utf8(body).unwrap())
        };
        tokio::time::timeout(LIMIT, read).await.unwrap()
    }

    /// How many bytes come until the server hangs up.
    async fn rest(&mut self) -> usize {
        let mut bytes = Vec::new();
        // An end with bytes that nobody read is a reset, which is as good.
        let _end = tokio::time::timeout(LIMIT, self.0.read_to_end(&mut bytes))
            .await
            .expect("the server hangs up");
        bytes.len()
    }

    async fn is_answered(&mut self) {
        self.send(GET).await;
        let answer = self.answer().await;
        assert!(answer.starts_with("http/1.1 200"), "{answer}");
        assert!(answer.ends_with("quick"), "{answer}");
    }
}

fn table(connections: usize) -> (Arc<Connections>, Arc<TurnedAway>) {
    let metrics = Metrics::new();
    let limits = ConnectionLimits {
        connections,
        ..ConnectionLimits::default()
    };
    let turned_away = Arc::clone(metrics.turned_away());
    (Connections::new(limits, &metrics), turned_away)
}

async fn has_to_go(connection: &Connection) -> bool {
    tokio::time::timeout(Duration::from_millis(20), connection.signal.notified())
        .await
        .is_ok()
}

#[tokio::test]
async fn the_connection_without_a_request_for_the_longest_goes() {
    let (connections, turned_away) = table(3);
    let first = connections.open().unwrap();
    let second = connections.open().unwrap();
    let third = connections.open().unwrap();
    assert_eq!(turned_away.count(Reason::ConnectionNeeded), 0);
    // The first one has a request, and the second one had one.
    assert!(first.enter(Phase::Busy));
    assert!(second.enter(Phase::Busy));
    assert!(second.enter(Phase::Idle));
    let fourth = connections.open().unwrap();
    assert_eq!(turned_away.count(Reason::ConnectionNeeded), 1);
    assert!(has_to_go(&third).await);
    assert!(!has_to_go(&first).await);
    assert!(!has_to_go(&second).await);
    // Whatever it does now, it goes, and no request of it begins.
    for phase in [Phase::Busy, Phase::Idle, Phase::Head, Phase::Busy] {
        assert!(!third.enter(phase));
    }
    assert_eq!(turned_away.connections().get(), 4);
    drop(third);
    assert_eq!(turned_away.connections().get(), 3);
    let fifth = connections.open().unwrap();
    assert!(has_to_go(&second).await);
    drop(second);
    // Nobody is left who could go.
    assert!(fourth.enter(Phase::Busy) && fifth.enter(Phase::Busy));
    assert!(connections.open().is_none());
    assert_eq!(turned_away.count(Reason::NoConnection), 1);
    assert_eq!(turned_away.count(Reason::ConnectionNeeded), 2);
    assert_eq!(turned_away.connections().get(), 3);
    drop(first);
    let _sixth = connections.open().unwrap();
    assert_eq!(turned_away.count(Reason::ConnectionNeeded), 2);
}

#[tokio::test]
async fn how_long_the_server_listens() {
    let (connections, _) = table(1);
    let limits = connections.limits;
    let connection = connections.open().unwrap();
    let since = || lock(&connection.standing).since;
    let head = |since: Instant| Some((since + limits.head_time, true));
    assert!(connection.had_no_request());
    assert_eq!(connection.deadline(), head(since()));
    // The time of the first head begins with the connection, not with its first byte.
    connection.heard();
    assert!(connection.had_no_request());
    assert!(connection.enter(Phase::Busy));
    assert!(!connection.had_no_request());
    connection.heard();
    assert_eq!(connection.deadline(), None);
    assert!(connection.enter(Phase::Idle));
    assert_eq!(
        connection.deadline(),
        Some((since() + limits.idle_time, false))
    );
    connection.heard();
    assert_eq!(connection.deadline(), head(since()));
    let began = since();
    connection.heard();
    assert_eq!(since(), began);
    assert!(!connection.had_no_request());
}

#[test]
fn the_defaults_fit_together() {
    let limits = ConnectionLimits::default();
    let requests = crate::request_places::RequestLimits::default();
    // There is always a connection without a request that can go.
    let all = requests.strangers + requests.accounts + requests.kept.all + requests.probes;
    assert!(all < limits.connections);
    // Nobody can take all of the places for ending something.
    let kept = requests.kept;
    assert!(kept.per_sender < kept.per_account && kept.per_account < kept.all);
    // Caddy keeps a connection for two minutes.
    assert!(limits.idle_time > Duration::from_mins(2));
    // `docker stop` kills after ten seconds.
    assert!(limits.stop_time < Duration::from_secs(10));
    let copies = crate::hosting::CopyLimits::default();
    assert!(limits.answers.stalled >= copies.stalled);
    assert!(limits.answers.grace >= copies.grace);
    assert!(limits.answers.bytes_per_second < copies.bytes_per_second);
}

#[tokio::test]
async fn half_a_head_is_not_awaited_forever() {
    let server = Server::start(ConnectionLimits {
        head_time: SHORT,
        ..patient()
    })
    .await;
    let mut half = server.client().await;
    half.send(HALF).await;
    assert_eq!(half.rest().await, 0);
    assert_eq!(server.turned_away.count(Reason::HeadTooSlow), 1);
    assert_eq!(server.client().await.rest().await, 0, "it said nothing");
    // One that always sends a little.
    let mut little = server.client().await;
    let began = Clock::now();
    while little.tries_to_send("G").await.is_ok() {
        assert!(began.elapsed() < LIMIT);
        sleep(Duration::from_millis(10)).await;
    }
    server.counted(Reason::HeadTooSlow, 3).await;
    server.open(0).await;
    // The pause between two requests is no head, and the next head has the same time again.
    let mut client = server.client().await;
    client.is_answered().await;
    sleep(3 * SHORT).await;
    client.is_answered().await;
    client.send(HALF).await;
    assert_eq!(client.rest().await, 0);
    server.counted(Reason::HeadTooSlow, 4).await;
}

#[tokio::test]
async fn a_slow_head_is_awaited_for_a_while() {
    let server = Server::start(patient()).await;
    let mut client = server.client().await;
    for _ in 0..2 {
        for piece in GET.as_bytes().chunks(20) {
            client.send(std::str::from_utf8(piece).unwrap()).await;
            sleep(Duration::from_millis(20)).await;
        }
        assert!(client.answer().await.ends_with("quick"));
    }
    server.nobody_was_turned_away();
}

#[tokio::test]
async fn an_unused_connection_ends() {
    let server = Server::start(ConnectionLimits {
        idle_time: SHORT,
        ..patient()
    })
    .await;
    let mut client = server.client().await;
    // This is not the pause between two requests.
    sleep(3 * SHORT).await;
    client.is_answered().await;
    assert_eq!(client.rest().await, 0);
    server.open(0).await;
    server.nobody_was_turned_away();
}

#[tokio::test]
async fn a_request_may_take_longer_than_a_head() {
    let server = Server::start(ConnectionLimits {
        head_time: SHORT,
        idle_time: SHORT,
        ..patient()
    })
    .await;
    let mut client = server.works_for_a_client().await;
    let mut sends = server.client().await;
    sends
        .send("POST /length HTTP/1.1\r\nHost: a\r\nContent-Length: 4\r\n\r\nab")
        .await;
    sleep(3 * SHORT).await;
    server.go_on.notify_one();
    assert!(client.answer().await.ends_with("waited"));
    sends.send("cd").await;
    assert!(sends.answer().await.ends_with('4'));
    server.nobody_was_turned_away();
}

#[tokio::test]
async fn an_answer_that_nobody_takes_ends() {
    let server = Server::start(ConnectionLimits {
        answers: Patience {
            stalled: SHORT,
            ..patient().answers
        },
        ..patient()
    })
    .await;
    let mut client = server.client().await;
    client.send("GET /large HTTP/1.1\r\nHost: a\r\n\r\n").await;
    server.counted(Reason::AnswerTooSlow, 1).await;
    server.open(0).await;
    assert!(client.rest().await < LARGE);
}

#[tokio::test]
async fn an_answer_that_is_taken_too_slowly_ends() {
    let server = Server::start(ConnectionLimits {
        answers: Patience {
            stalled: NEVER,
            grace: Duration::ZERO,
            bytes_per_second: u64::MAX,
        },
        ..patient()
    })
    .await;
    let mut client = server.client().await;
    client.send("GET /large HTTP/1.1\r\nHost: a\r\n\r\n").await;
    // Until the buffers are full. More is no harm.
    sleep(SHORT).await;
    assert!(client.rest().await < LARGE);
    server.counted(Reason::AnswerTooSlow, 1).await;
}

/// #547: what one answer was slow with does not count for the next one on the same connection, nor what another one took quickly.
#[tokio::test]
async fn every_answer_has_its_own_time() {
    let (connections, turned_away) = table(1);
    let connection = connections.open().unwrap();
    let mut watched = Watched::new(Ended::default(), Arc::clone(&connection));
    let limits = connections.limits.answers;
    let slow = limits.grace + Duration::from_secs(1);
    for _answer in 0..3 {
        assert!(connection.enter(Phase::Busy));
        assert_eq!(watched.write(b"abc").await.unwrap(), 3);
        assert_eq!((watched.waited, watched.taken), (Duration::ZERO, 3));
        // Pieces of one answer count together, also when nothing is left to send between them.
        watched.flush().await.unwrap();
        assert_eq!(watched.write(b"de").await.unwrap(), 2);
        assert_eq!(watched.taken, 5);
        watched.waited = limits.grace;
        assert_eq!(watched.write(b"f").await.unwrap(), 1);
        watched.flush().await.unwrap();
        assert!(connection.enter(Phase::Idle));
    }
    // The next requests are here before the answer is taken: they win no time for it.
    assert!(connection.enter(Phase::Busy));
    assert_eq!(watched.write(b"abc").await.unwrap(), 3);
    for _request in 0..3 {
        assert!(connection.enter(Phase::Idle) && connection.enter(Phase::Busy));
        watched.waited = limits.grace;
        assert_eq!(watched.write(b"abc").await.unwrap(), 3);
    }
    assert_eq!((watched.waited, watched.taken), (limits.grace, 12));
    watched.waited = slow;
    let _late = watched.write(b"abc").await.unwrap_err();
    assert_eq!(turned_away.count(Reason::AnswerTooSlow), 1);
}

/// A server on which what a client takes buys it no time.
async fn impatient_after(grace: Duration) -> Server {
    let answers = Patience {
        stalled: NEVER,
        grace,
        bytes_per_second: u64::MAX,
    };
    Server::start(ConnectionLimits {
        answers,
        ..patient()
    })
    .await
}

const ASKS_FOR_MUCH: &str = "GET /large HTTP/1.1\r\nHost: a\r\n\r\n";

/// The same through the HTTP library: two answers on one connection are too slow together, and none of them alone.
#[tokio::test]
async fn an_answer_does_not_pay_for_the_one_before() {
    // Both waits together are longer than this, and each leaves half of it for the 32 MiB.
    let server = impatient_after(Duration::from_secs(10)).await;
    let mut client = server.client().await;
    for _answer in 0..2 {
        client.send(ASKS_FOR_MUCH).await;
        sleep(Duration::from_millis(5200)).await;
        assert!(client.answer().await.len() > LARGE);
        client.is_answered().await;
    }
    server.nobody_was_turned_away();
}

/// Whoever takes an answer slowly and sends small requests meanwhile is cut off all the same.
#[tokio::test]
async fn small_requests_win_no_time_for_a_slow_answer() {
    let server = impatient_after(Duration::from_millis(600)).await;
    // On a new connection: after a large answer that was taken quickly, the system takes the next one whole, and nobody waits.
    let mut client = server.client().await;
    client.send(ASKS_FOR_MUCH).await;
    let mut piece = vec![0; 64 * 1024];
    let began = Clock::now();
    while server.turned_away.count(Reason::AnswerTooSlow) == 0 {
        assert!(began.elapsed() < LIMIT);
        let _sent = client.tries_to_send(GET).await;
        sleep(Duration::from_millis(25)).await;
        // It takes more than ten seconds at this speed.
        let _taken = client.takes(&mut piece).await;
    }
    server.counted(Reason::AnswerTooSlow, 1).await;
}

#[tokio::test]
async fn a_slow_answer_is_sent_to_its_end() {
    let server = Server::start(patient()).await;
    let mut client = server.client().await;
    client
        .send("GET /large HTTP/1.1\r\nHost: a\r\nConnection: close\r\n\r\n")
        .await;
    sleep(SHORT).await;
    assert!(client.rest().await > LARGE);
    server.nobody_was_turned_away();
}

#[tokio::test]
async fn a_large_head_is_refused() {
    let server = Server::start(ConnectionLimits {
        head_bytes: 16 * 1024,
        ..patient()
    })
    .await;
    let with = |length| {
        let long = "a".repeat(length);
        format!("GET /quick HTTP/1.1\r\nHost: a\r\nX-Long: {long}\r\n\r\n")
    };
    let mut client = server.client().await;
    client.send(&with(8 * 1024)).await;
    assert!(client.answer().await.ends_with("quick"));
    let _broken = client.tries_to_send(&with(64 * 1024)).await;
    let answer = client.answer().await;
    assert!(answer.starts_with("http/1.1 431"), "{answer}");
}

#[tokio::test]
async fn whoever_says_nothing_keeps_nobody_out() {
    let server = Server::start(ConnectionLimits {
        connections: 3,
        ..patient()
    })
    .await;
    let mut works = server.works_for_a_client().await;
    let mut silent = server.client().await;
    server.open(2).await;
    let mut half = server.client().await;
    half.send(HALF).await;
    server.open(3).await;
    server.client().await.is_answered().await;
    assert_eq!(silent.rest().await, 0);
    // The client that was answered has gone, or goes next; either way there is room.
    for _ in 0..5 {
        server.client().await.is_answered().await;
    }
    server.go_on.notify_one();
    assert!(works.answer().await.ends_with("waited"));
}

#[tokio::test]
async fn without_a_connection_that_can_go_the_new_one_is_closed() {
    let server = Server::start(ConnectionLimits {
        connections: 1,
        ..patient()
    })
    .await;
    let mut works = server.works_for_a_client().await;
    assert_eq!(server.client().await.rest().await, 0);
    assert_eq!(server.turned_away.count(Reason::NoConnection), 1);
    server.go_on.notify_one();
    assert!(works.answer().await.ends_with("waited"));
}

/// What the HTTP library has of an answer does not hold the connection, but what is still to come does.
#[tokio::test]
async fn an_answer_that_nobody_takes_holds_the_connection_only_while_it_is_made() {
    for (path, holds) in [("/large", false), ("/pieces", true)] {
        let server = Server::start(ConnectionLimits {
            connections: 1,
            ..patient()
        })
        .await;
        let mut client = server.client().await;
        client
            .send(&format!("GET {path} HTTP/1.1\r\nHost: a\r\n\r\n"))
            .await;
        // The first byte is on its way after the library took all that there is.
        let first = tokio::time::timeout(LIMIT, client.0.read_u8()).await;
        assert_eq!(first.unwrap().unwrap(), b'H');
        let mut next = server.client().await;
        if holds {
            assert_eq!(next.rest().await, 0);
            assert_eq!(server.turned_away.count(Reason::NoConnection), 1);
            assert_eq!(server.turned_away.count(Reason::ConnectionNeeded), 0);
        } else {
            next.is_answered().await;
            assert!(client.rest().await < LARGE, "it was cut off");
            assert_eq!(server.turned_away.count(Reason::ConnectionNeeded), 1);
            assert_eq!(server.turned_away.count(Reason::NoConnection), 0);
        }
    }
}

#[tokio::test]
async fn the_pause_begins_when_the_client_has_the_answer() {
    let (connections, _) = table(1);
    let connection = connections.open().unwrap();
    let since = || lock(&connection.standing).since;
    let mut watched = Watched::new(Ended::default(), Arc::clone(&connection));
    for (phase, moves) in [(Phase::Busy, false), (Phase::Idle, true)] {
        assert!(connection.enter(phase));
        for (blocked, moves) in [(false, false), (true, moves)] {
            let before = since();
            std::future::poll_fn(|cx| {
                if blocked {
                    assert!(watched.sent(cx, Poll::Pending).is_pending());
                }
                Poll::Ready(())
            })
            .await;
            sleep(Duration::from_millis(5)).await;
            let _taken = std::future::poll_fn(|cx| watched.sent(cx, Poll::Ready(Ok(1))))
                .await
                .unwrap();
            assert_eq!(since() > before, moves, "{phase:?}, {blocked}");
        }
    }
}

#[tokio::test]
async fn a_stop_waits_for_requests_only() {
    let mut server = Server::start(patient()).await;
    let mut works = server.works_for_a_client().await;
    let mut silent = server.client().await;
    let mut half = server.client().await;
    half.send(HALF).await;
    let mut idle = server.client().await;
    idle.is_answered().await;
    let mut half_again = server.client().await;
    half_again.is_answered().await;
    half_again.send(HALF).await;
    server.open(5).await;
    server.stop();
    for client in [&mut silent, &mut half, &mut idle, &mut half_again] {
        assert_eq!(client.rest().await, 0);
    }
    server.open(1).await;
    assert!(TcpStream::connect(server.address).await.is_err());
    assert!(!server.ended.is_finished());
    server.go_on.notify_one();
    assert!(works.answer().await.ends_with("waited"));
    assert_eq!(works.rest().await, 0, "it is not kept for another request");
    server.ends().await;
}

#[tokio::test]
async fn a_stop_does_not_wait_forever() {
    let mut server = Server::start(ConnectionLimits {
        stop_time: SHORT,
        ..patient()
    })
    .await;
    let mut works = server.works_for_a_client().await;
    server.stop();
    assert_eq!(works.rest().await, 0);
    assert_eq!(server.turned_away.connections().get(), 0);
    server.ends().await;
}

/// A stream that is at its end and notes what it is asked for.
#[derive(Debug, Default)]
struct Ended {
    vectored: bool,
    asked: Vec<&'static str>,
}

impl AsyncRead for Ended {
    fn poll_read(
        self: Pin<&mut Self>,
        _cx: &mut Context<'_>,
        _buffer: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }
}

impl AsyncWrite for Ended {
    fn poll_write(
        mut self: Pin<&mut Self>,
        _cx: &mut Context<'_>,
        bytes: &[u8],
    ) -> Poll<io::Result<usize>> {
        self.asked.push("write");
        Poll::Ready(Ok(bytes.len()))
    }

    fn poll_flush(mut self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        self.asked.push("flush");
        Poll::Ready(Ok(()))
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        self.asked.push("shutdown");
        Poll::Ready(Ok(()))
    }

    fn is_write_vectored(&self) -> bool {
        self.vectored
    }
}

#[tokio::test]
async fn a_watched_stream_is_the_stream() {
    let (connections, _) = table(2);
    for vectored in [true, false] {
        let connection = connections.open().unwrap();
        assert!(connection.enter(Phase::Busy) && connection.enter(Phase::Idle));
        let stream = Ended {
            vectored,
            ..Ended::default()
        };
        let mut watched = Watched::new(stream, Arc::clone(&connection));
        assert_eq!(watched.is_write_vectored(), vectored);
        assert_eq!(watched.write(b"abc").await.unwrap(), 3);
        assert_eq!(watched.taken, 3);
        watched.flush().await.unwrap();
        watched.shutdown().await.unwrap();
        assert_eq!(watched.stream.asked, ["write", "flush", "shutdown"]);
        // The end of the stream is no part of a head.
        assert_eq!(watched.read(&mut [0; 8]).await.unwrap(), 0);
        assert_eq!(lock(&connection.standing).phase, Phase::Idle);
    }
}
