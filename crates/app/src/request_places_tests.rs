use axum::http::StatusCode;
use axum::response::IntoResponse as _;
use tokio::sync::mpsc;

use super::*;
use crate::metrics::Metrics;
use crate::problem::ProblemKind;
use crate::resource::read_body;

const NEVER: Duration = Duration::from_hours(1);
const LIMIT: Duration = Duration::from_secs(30);

fn limits(grace: Duration) -> RequestLimits {
    RequestLimits {
        strangers: 2,
        accounts: 3,
        per_account: 2,
        kept: KeptPlaces {
            all: 3,
            per_account: 2,
            per_sender: 1,
        },
        probes: 1,
        bodies: BodyPace {
            grace,
            bytes_per_second: 1024,
        },
    }
}

fn requests(grace: Duration) -> Arc<Requests> {
    with(limits(grace))
}

fn with(limits: RequestLimits) -> Arc<Requests> {
    Requests::new(limits, Arc::clone(Metrics::new().turned_away()))
}

/// The session `number` of an account.
const fn session(user_id: i64, number: i64) -> Who {
    Who::Account(Sender {
        user_id,
        credential: Credential::Session(number),
    })
}

/// The one session of an account.
const fn account(user_id: i64) -> Who {
    session(user_id, user_id)
}

/// How many requests each account has.
fn shares(requests: &Requests) -> BTreeMap<i64, usize> {
    let table = requests.table();
    let users = table.shares.0.keys();
    users
        .map(|id| (*id, table.shares.of_account(*id)))
        .collect()
}

fn refused(result: Result<Arc<RequestPlace>, Problem>) -> String {
    let problem = result.unwrap_err();
    assert_eq!(problem.kind(), ProblemKind::TooManyRequests);
    format!("{problem:?}")
}

/// A body whose pieces come when the test sends them.
struct Pieces(mpsc::Receiver<Bytes>);

impl futures_core::Stream for Pieces {
    type Item = Result<Bytes, std::io::Error>;

    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        self.0.poll_recv(cx).map(|piece| piece.map(Ok))
    }
}

type Read = tokio::task::JoinHandle<Result<Vec<u8>, Problem>>;

/// A request whose handler reads the body. The place is free when the reading ends.
fn reading(place: Arc<RequestPlace>) -> (mpsc::Sender<Bytes>, Read) {
    let (sender, receiver) = mpsc::channel(8);
    let request = place.receive(Request::new(Body::from_stream(Pieces(receiver))));
    let read = tokio::spawn(async move {
        let _place = place;
        let (parts, body) = request.into_parts();
        read_body(&parts, body).await
    });
    (sender, read)
}

async fn result(read: Read) -> Result<Vec<u8>, Problem> {
    tokio::time::timeout(LIMIT, read).await.unwrap().unwrap()
}

/// Waits until so many requests in the pool of `who` are waited for.
async fn waited_for(requests: &Requests, who: Who, count: usize) {
    tokio::time::timeout(LIMIT, async {
        while requests.table().pool(who).line.len() != count {
            sleep(Duration::from_millis(2)).await;
        }
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn everybody_has_places_of_their_own() {
    let requests = requests(NEVER);
    let strangers = [(); 2].map(|()| requests.begin(Who::Stranger, false).unwrap());
    assert!(refused(requests.begin(Who::Stranger, false)).contains("as the server takes at once"));
    let probe = requests.begin(Who::Probe, false).unwrap();
    let _refused = refused(requests.begin(Who::Probe, false));
    let own = [(); 2].map(|()| requests.begin(account(1), false).unwrap());
    assert!(refused(requests.begin(account(1), false)).contains("2 requests of this account"));
    let other = requests.begin(account(2), false).unwrap();
    // The third place of accounts was the last one.
    assert!(refused(requests.begin(account(2), false)).contains("as the server takes at once"));
    let turned_away = &requests.turned_away;
    assert_eq!(turned_away.count(Reason::NoPlace), 3);
    assert_eq!(turned_away.count(Reason::AccountFull), 1);
    assert_eq!(turned_away.count(Reason::PlaceNeeded), 0);
    drop(own);
    assert_eq!(shares(&requests), BTreeMap::from([(2, 1)]));
    let _both = [2, 1].map(|id| requests.begin(account(id), false).unwrap());
    drop((strangers, probe, other));
    let _stranger = requests.begin(Who::Stranger, false).unwrap();
    let _probe = requests.begin(Who::Probe, false).unwrap();
    assert_eq!(requests.table().strangers.taken, 1);
    assert_eq!(shares(&requests), BTreeMap::from([(1, 1), (2, 1)]));
}

#[tokio::test]
async fn a_body_that_does_not_come_is_not_awaited_forever() {
    let requests = requests(Duration::from_millis(100));
    let (sender, read) = reading(requests.begin(account(1), false).unwrap());
    sender.send(Bytes::from_static(b"{")).await.unwrap();
    let problem = result(read).await.unwrap_err();
    assert_eq!(problem.kind(), ProblemKind::Timeout);
    assert!(format!("{problem:?}").contains("the body came too slowly"));
    assert_eq!(requests.turned_away.count(Reason::BodyTooSlow), 1);
    assert_eq!(requests.table().accounts.taken, 0);
    // One that always sends a little.
    let (sender, read) = reading(requests.begin(Who::Stranger, false).unwrap());
    while sender.send(Bytes::from_static(b" ")).await.is_ok() {
        sleep(Duration::from_millis(5)).await;
    }
    assert_eq!(result(read).await.unwrap_err().kind(), ProblemKind::Timeout);
}

#[tokio::test]
async fn a_slow_body_is_awaited_for_a_while() {
    let requests = requests(NEVER);
    let (sender, read) = reading(requests.begin(Who::Stranger, false).unwrap());
    for piece in ["a", "", "bc", "d"] {
        sleep(Duration::from_millis(20)).await;
        sender.send(Bytes::from(piece)).await.unwrap();
    }
    drop(sender);
    assert_eq!(result(read).await.unwrap(), b"abcd");
    let table = requests.table();
    assert_eq!((table.strangers.taken, table.strangers.line.len()), (0, 0));
}

#[tokio::test]
async fn what_has_arrived_buys_time() {
    let requests = requests(Duration::from_secs(10));
    let place = requests.begin(Who::Stranger, false).unwrap();
    let mut body = Arriving::new(Body::empty(), place);
    for (received, waited, left) in [
        (0, 0, 10),
        (1023, 0, 10),
        (1024, 0, 11),
        (16 * 1024, 20, 6),
        (0, 10, 0),
        (0, 11, 0),
    ] {
        body.received = received;
        body.waited = Duration::from_secs(waited);
        assert_eq!(
            body.left(),
            Duration::from_secs(left),
            "{received} {waited}"
        );
    }
}

#[tokio::test]
async fn the_time_counts_over_all_pieces() {
    let requests = requests(NEVER);
    let place = requests.begin(Who::Stranger, false).unwrap();
    let (sender, receiver) = mpsc::channel(8);
    let mut body = Arriving::new(Body::from_stream(Pieces(receiver)), place);
    let pause = Duration::from_millis(20);
    for length in [3, 4] {
        let before = body.waited;
        let sender = sender.clone();
        let sent = tokio::spawn(async move {
            sleep(pause).await;
            sender.send(Bytes::from(vec![b'a'; length])).await.unwrap();
        });
        let frame = std::future::poll_fn(|cx| Pin::new(&mut body).poll_frame(cx)).await;
        assert_eq!(frame.unwrap().unwrap().into_data().unwrap().len(), length);
        assert!(body.waited >= before + pause / 2, "{:?}", body.waited);
        sent.await.unwrap();
    }
    assert_eq!(body.received, 7);
}

/// The one who has been waited for the longest goes, also when it sends a little now and then, and never one whose body is here.
#[tokio::test]
async fn a_stranger_who_keeps_a_place_makes_room() {
    let requests = requests(NEVER);
    let (first, first_read) = reading(requests.begin(Who::Stranger, false).unwrap());
    waited_for(&requests, Who::Stranger, 1).await;
    let (second, second_read) = reading(requests.begin(Who::Stranger, false).unwrap());
    waited_for(&requests, Who::Stranger, 2).await;
    first.send(Bytes::from_static(b"a")).await.unwrap();
    // It is read, and the next piece is waited for.
    while first.capacity() < first.max_capacity() {
        sleep(Duration::from_millis(2)).await;
    }
    let third = requests.begin(Who::Stranger, false).unwrap();
    let problem = result(first_read).await.unwrap_err();
    assert_eq!(problem.kind(), ProblemKind::TooManyRequests);
    assert!(format!("{problem:?}").contains("needed the place"));
    assert_eq!(requests.turned_away.count(Reason::PlaceNeeded), 1);
    assert_eq!(
        problem.into_response().status(),
        StatusCode::TOO_MANY_REQUESTS
    );
    second.send(Bytes::from_static(b"b")).await.unwrap();
    drop(second);
    assert_eq!(result(second_read).await.unwrap(), b"b");
    // Now one place is free, and nobody waits for either of the two.
    let _fourth = requests.begin(Who::Stranger, false).unwrap();
    let _refused = refused(requests.begin(Who::Stranger, false));
    drop(third);
    let _fifth = requests.begin(Who::Stranger, false).unwrap();
}

/// When an account has no more places, one of its own requests goes, and none of another account.
#[tokio::test]
async fn an_account_makes_room_for_itself() {
    let requests = Requests::new(
        RequestLimits {
            accounts: 8,
            ..limits(NEVER)
        },
        Arc::clone(Metrics::new().turned_away()),
    );
    // The one of somebody else has been waited for the longest of all.
    let (other, other_read) = reading(requests.begin(account(2), false).unwrap());
    waited_for(&requests, account(1), 1).await;
    let (_first, first_read) = reading(requests.begin(account(1), false).unwrap());
    waited_for(&requests, account(1), 2).await;
    let (_second, second_read) = reading(requests.begin(account(1), false).unwrap());
    waited_for(&requests, account(1), 3).await;
    let third = requests.begin(account(1), false).unwrap();
    let problem = result(first_read).await.unwrap_err();
    assert!(format!("{problem:?}").contains("needed the place"));
    let fourth = requests.begin(account(1), false).unwrap();
    let _gone = result(second_read).await.unwrap_err();
    // Both are at work now.
    assert!(refused(requests.begin(account(1), false)).contains("2 requests of this account"));
    assert_eq!(requests.turned_away.count(Reason::PlaceNeeded), 2);
    assert_eq!(requests.turned_away.count(Reason::AccountFull), 1);
    assert_eq!(requests.turned_away.count(Reason::NoPlace), 0);
    other.send(Bytes::from_static(b"o")).await.unwrap();
    drop(other);
    assert_eq!(result(other_read).await.unwrap(), b"o");
    drop((third, fourth));
    assert_eq!(requests.table().accounts.taken, 0);
}

/// When all places of accounts are taken, one request goes, whoever comes and whosever it is.
#[tokio::test]
async fn accounts_make_room_for_each_other() {
    let requests = requests(NEVER);
    let mut reads = Vec::new();
    for (id, count) in [(1, 1), (2, 2), (2, 3)] {
        reads.push(reading(requests.begin(account(id), false).unwrap()));
        waited_for(&requests, account(id), count).await;
    }
    // The account and the server are full, and one that goes is enough for both.
    let own = requests.begin(account(2), false).unwrap();
    assert_eq!(requests.table().accounts.line.len(), 2);
    let (_sender, second) = reads.remove(1);
    let _gone = result(second).await.unwrap_err();
    let third = requests.begin(account(3), false).unwrap();
    let (_sender, first) = reads.remove(0);
    let _gone = result(first).await.unwrap_err();
    assert_eq!(requests.turned_away.count(Reason::PlaceNeeded), 2);
    drop((own, third));
}

/// The place belongs to the answer until there is no more of it to come, and nobody is sent away for it.
#[tokio::test]
async fn an_answer_keeps_the_place() {
    let requests = requests(NEVER);
    for who in [Who::Stranger, account(1)] {
        let answers = [(); 2].map(|()| {
            let place = requests.begin(who, false).unwrap();
            place.answer(Body::from("answer").into_response())
        });
        let _refused = refused(requests.begin(who, false));
        for answer in answers {
            let body = axum::body::to_bytes(answer.into_body(), 100).await;
            assert_eq!(body.unwrap(), "answer");
        }
        let _place = requests.begin(who, false).unwrap();
        assert_eq!(requests.table().pool(who).taken, 1);
    }
}

/// A handler that gave up on the body, for example because it is too large, does not wait for it any more.
#[tokio::test]
async fn nobody_waits_for_a_body_after_the_answer() {
    let requests = requests(NEVER);
    for who in [Who::Stranger, account(1)] {
        let place = requests.begin(who, false).unwrap();
        let (_sender, receiver) = mpsc::channel(8);
        let request = place.receive(Request::new(Body::from_stream(Pieces(receiver))));
        let mut body = request.into_body();
        let first =
            std::future::poll_fn(|cx| Poll::Ready(Pin::new(&mut body).poll_frame(cx).is_pending()));
        assert!(first.await);
        assert_eq!(requests.table().pool(who).line.len(), 1);
        let _answer = place.answer(Body::from("too large").into_response());
        assert_eq!(requests.table().pool(who).line.len(), 0);
    }
}

#[tokio::test]
async fn a_body_on_its_way_says_how_long_it_is() {
    let requests = requests(NEVER);
    let place = requests.begin(Who::Stranger, false).unwrap();
    let body = place.receive(Request::new(Body::from("0123456789")));
    assert_eq!(body.body().size_hint().exact(), Some(10));
    assert!(!body.body().is_end_stream());
    let none = place.receive(Request::new(Body::empty()));
    assert!(none.body().is_end_stream());
}

/// Requests that wait for their bodies, by the session that they are from.
struct Waiting {
    requests: Arc<Requests>,
    reads: Vec<(Who, mpsc::Sender<Bytes>, Read)>,
}

impl Waiting {
    async fn add(&mut self, who: Who, count: usize) {
        for _ in 0..count {
            let (sender, read) = reading(self.requests.begin(who, false).unwrap());
            self.reads.push((who, sender, read));
            let left = self.left().await;
            waited_for(&self.requests, who, left.len()).await;
        }
    }

    /// Whose are still waited for.
    async fn left(&mut self) -> Vec<Who> {
        // Whoever was told to go does so as soon as it runs.
        sleep(Duration::from_millis(20)).await;
        self.reads.retain(|(_, _, read)| !read.is_finished());
        self.reads.iter().map(|(who, _, _)| *who).collect()
    }
}

fn waiting(per_account: usize) -> Waiting {
    let limits = RequestLimits {
        accounts: 100,
        per_account,
        ..limits(NEVER)
    };
    Waiting {
        requests: with(limits),
        reads: Vec::new(),
    }
}

/// #547: a flood of half bodies out of one session ends its own and never those of another session of the account, however long that one is awaited.
#[tokio::test]
async fn a_session_with_many_requests_makes_room_itself() {
    let (owner, thief) = (session(1, 1), session(1, 2));
    let mut waiting = waiting(8);
    waiting.add(owner, 1).await;
    waiting.add(thief, 7).await;
    waiting.add(thief, 10).await;
    let left = waiting.left().await;
    assert_eq!(left.iter().filter(|who| **who == owner).count(), 1);
    assert_eq!(left.len(), 8);
    // The owner sends more, and none of the own requests goes for it either: a quarter of the places is what a session gets like that.
    waiting.add(owner, 1).await;
    let left = waiting.left().await;
    assert_eq!(left.iter().filter(|who| **who == owner).count(), 2);
    waiting.add(owner, 1).await;
    let left = waiting.left().await;
    assert_eq!(left.iter().filter(|who| **who == owner).count(), 2);
    assert_eq!(left.len(), 8);
}

/// Whoever has much does not send away what somebody has who has less, not even when the server is at work for all of it.
#[tokio::test]
async fn a_session_with_many_requests_takes_nothing_from_one_with_few() {
    let (owner, thief) = (session(1, 1), session(1, 2));
    let mut waiting = waiting(8);
    let requests = Arc::clone(&waiting.requests);
    let mut works: Vec<_> = (0..5)
        .map(|_| requests.begin(thief, false).unwrap())
        .collect();
    waiting.add(owner, 3).await;
    let _refused = refused(requests.begin(thief, false));
    assert_eq!(waiting.left().await, [owner; 3]);
    // The owner has a large part too, and somebody else has as much and not more.
    works.truncate(3);
    let _more = [(); 2].map(|()| requests.begin(owner, false).unwrap());
    assert_eq!(requests.turned_away.count(Reason::PlaceNeeded), 0);
    // Of another one that has more, one goes.
    let _new = requests.begin(thief, false).unwrap();
    assert_eq!(waiting.left().await, [owner; 2]);
    assert_eq!(requests.turned_away.count(Reason::PlaceNeeded), 1);
}

/// Whoever has nothing yet has no more than anybody, so its first request looks for a flood too: a thief with a flood out of one session cannot push out
/// the owner with single requests of a token.
#[tokio::test]
async fn the_first_request_of_a_session_takes_from_a_flood() {
    let (owner, thief) = (session(1, 1), session(1, 2));
    let mut waiting = waiting(8);
    waiting.add(owner, 1).await;
    waiting.add(thief, 7).await;
    let requests = Arc::clone(&waiting.requests);
    let mut works = Vec::new();
    for number in 3..8 {
        works.push(requests.begin(session(1, number), false).unwrap());
        assert_eq!(waiting.left().await.first(), Some(&owner));
    }
    // The flood has two left, which is a quarter. Below that nobody has a large part, and the oldest body goes.
    assert_eq!(waiting.left().await, [owner, thief, thief]);
    works.push(requests.begin(session(1, 8), false).unwrap());
    assert_eq!(waiting.left().await, [owner, thief]);
    works.push(requests.begin(session(1, 9), false).unwrap());
    assert_eq!(waiting.left().await, [thief]);
}

/// With two floods in one account, the smaller one takes from the larger one before it takes from the owner, who has been waited for the longest.
#[tokio::test]
async fn a_small_flood_takes_from_a_larger_one_first() {
    let (owner, small, large) = (session(1, 1), session(1, 2), session(1, 3));
    let mut waiting = waiting(20);
    let requests = Arc::clone(&waiting.requests);
    let _works: Vec<_> = (0..15)
        .map(|_| requests.begin(large, false).unwrap())
        .collect();
    waiting.add(owner, 1).await;
    waiting.add(small, 2).await;
    waiting.add(large, 2).await;
    let _third = requests.begin(small, false).unwrap();
    assert_eq!(waiting.left().await, [owner, small, small, large]);
    let _fourth = requests.begin(small, false).unwrap();
    assert_eq!(waiting.left().await, [owner, small, small]);
    // Nobody else is left who can go.
    let _fifth = requests.begin(small, false).unwrap();
    assert_eq!(waiting.left().await, [small, small]);
    // With as many as itself it is the same as with more.
    let (first, second) = (session(2, 4), session(2, 5));
    waiting.add(session(2, 6), 1).await;
    waiting.add(first, 2).await;
    let _works: Vec<_> = (7..22)
        .map(|number| requests.begin(session(2, number), false).unwrap())
        .collect();
    let _two = [(); 2].map(|()| requests.begin(second, false).unwrap());
    let _new = requests.begin(second, false).unwrap();
    assert_eq!(waiting.left().await, [small, small, session(2, 6), first]);
}

/// Whoever has few requests gets a place while anybody of the account can go, the others first and then its own.
#[tokio::test]
async fn a_session_with_few_requests_gets_a_place() {
    let token = Who::Account(Sender {
        user_id: 1,
        credential: Credential::Token(1),
    });
    let (own, elsewhere) = (session(1, 1), account(2));
    let mut waiting = waiting(9);
    waiting.add(elsewhere, 1).await;
    waiting.add(own, 1).await;
    waiting.add(token, 1).await;
    let requests = Arc::clone(&waiting.requests);
    let _works: Vec<_> = (3..10)
        .map(|number| requests.begin(session(1, number), false).unwrap())
        .collect();
    // A token is not the session with the same number.
    let _second = requests.begin(own, false).unwrap();
    assert_eq!(waiting.left().await, [elsewhere, own]);
    let _third = requests.begin(own, false).unwrap();
    assert_eq!(waiting.left().await, [elsewhere]);
    assert!(refused(requests.begin(own, false)).contains("9 requests of this account"));
}

/// #547: what signs out or withdraws something finds a place when the account has none, and nothing else does.
#[tokio::test]
async fn a_few_places_are_kept_for_ending_something() {
    let requests = requests(NEVER);
    let works = [(); 2].map(|()| requests.begin(session(1, 1), false).unwrap());
    let counted = |requests: &Requests| {
        let table = requests.table();
        (table.accounts.taken, table.kept.all())
    };
    let kept = requests.begin(session(1, 1), true).unwrap();
    assert_eq!(counted(&requests), (2, 1));
    // One session has one of them, the account two, and nothing else can have the second one.
    let _refused = refused(requests.begin(session(1, 1), true));
    let _refused = refused(requests.begin(session(1, 2), false));
    let second = requests.begin(session(1, 2), true).unwrap();
    let _refused = refused(requests.begin(session(1, 3), true));
    // With another place free it takes that one.
    let other = requests.begin(session(2, 4), true).unwrap();
    assert_eq!(counted(&requests), (3, 2));
    // All of the accounts have no more: the third is the last.
    let third = requests.begin(session(3, 5), true).unwrap();
    let _refused = refused(requests.begin(session(4, 6), true));
    assert_eq!(counted(&requests), (3, 3));
    drop(kept);
    assert_eq!(counted(&requests), (3, 2));
    let _again = requests.begin(session(1, 1), true).unwrap();
    drop((second, third, other));
    assert_eq!(counted(&requests), (2, 1));
    drop(works);
    assert_eq!(counted(&requests), (0, 1));
    // They are for accounts.
    let _strangers = [(); 2].map(|()| requests.begin(Who::Stranger, false).unwrap());
    let _refused = refused(requests.begin(Who::Stranger, true));
}
