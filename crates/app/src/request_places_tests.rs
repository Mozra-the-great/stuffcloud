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
        probes: 1,
        bodies: BodyPace {
            grace,
            bytes_per_second: 1024,
        },
    }
}

fn requests(grace: Duration) -> Arc<Requests> {
    Requests::new(limits(grace), Arc::clone(Metrics::new().turned_away()))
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

/// Waits until so many requests of strangers are waited for.
async fn waited_for(requests: &Requests, count: usize) {
    tokio::time::timeout(LIMIT, async {
        while requests.table().strangers.line.len() != count {
            sleep(Duration::from_millis(2)).await;
        }
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn everybody_has_places_of_their_own() {
    let requests = requests(NEVER);
    let strangers = [(); 2].map(|()| requests.begin(Who::Stranger).unwrap());
    assert!(refused(requests.begin(Who::Stranger)).contains("as the server takes at once"));
    let probe = requests.begin(Who::Probe).unwrap();
    let _refused = refused(requests.begin(Who::Probe));
    let own = [(); 2].map(|()| requests.begin(Who::Account(1)).unwrap());
    assert!(refused(requests.begin(Who::Account(1))).contains("2 requests of this account"));
    let other = requests.begin(Who::Account(2)).unwrap();
    // The third place of accounts was the last one.
    assert!(refused(requests.begin(Who::Account(2))).contains("as the server takes at once"));
    let turned_away = &requests.turned_away;
    assert_eq!(turned_away.count(Reason::NoPlace), 3);
    assert_eq!(turned_away.count(Reason::AccountFull), 1);
    assert_eq!(turned_away.count(Reason::PlaceNeeded), 0);
    drop(own);
    assert_eq!(requests.table().by_account, BTreeMap::from([(2, 1)]));
    let _both = [2, 1].map(|id| requests.begin(Who::Account(id)).unwrap());
    drop((strangers, probe, other));
    let _stranger = requests.begin(Who::Stranger).unwrap();
    let _probe = requests.begin(Who::Probe).unwrap();
    assert_eq!(requests.table().strangers.taken, 1);
    assert_eq!(
        requests.table().by_account,
        BTreeMap::from([(1, 1), (2, 1)])
    );
}

#[tokio::test]
async fn a_body_that_does_not_come_is_not_awaited_forever() {
    let requests = requests(Duration::from_millis(100));
    let (sender, read) = reading(requests.begin(Who::Account(1)).unwrap());
    sender.send(Bytes::from_static(b"{")).await.unwrap();
    let problem = result(read).await.unwrap_err();
    assert_eq!(problem.kind(), ProblemKind::Timeout);
    assert!(format!("{problem:?}").contains("the body came too slowly"));
    assert_eq!(requests.turned_away.count(Reason::BodyTooSlow), 1);
    assert_eq!(requests.table().accounts.taken, 0);
    // One that always sends a little.
    let (sender, read) = reading(requests.begin(Who::Stranger).unwrap());
    while sender.send(Bytes::from_static(b" ")).await.is_ok() {
        sleep(Duration::from_millis(5)).await;
    }
    assert_eq!(result(read).await.unwrap_err().kind(), ProblemKind::Timeout);
}

#[tokio::test]
async fn a_slow_body_is_awaited_for_a_while() {
    let requests = requests(NEVER);
    let (sender, read) = reading(requests.begin(Who::Stranger).unwrap());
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
    let place = requests.begin(Who::Stranger).unwrap();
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
    let place = requests.begin(Who::Stranger).unwrap();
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
    let (first, first_read) = reading(requests.begin(Who::Stranger).unwrap());
    waited_for(&requests, 1).await;
    let (second, second_read) = reading(requests.begin(Who::Stranger).unwrap());
    waited_for(&requests, 2).await;
    first.send(Bytes::from_static(b"a")).await.unwrap();
    // It is read, and the next piece is waited for.
    while first.capacity() < first.max_capacity() {
        sleep(Duration::from_millis(2)).await;
    }
    let third = requests.begin(Who::Stranger).unwrap();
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
    let _fourth = requests.begin(Who::Stranger).unwrap();
    let _refused = refused(requests.begin(Who::Stranger));
    drop(third);
    let _fifth = requests.begin(Who::Stranger).unwrap();
}

async fn told(signal: &Notify) -> bool {
    tokio::time::timeout(Duration::from_millis(20), signal.notified())
        .await
        .is_ok()
}

#[tokio::test]
async fn a_stranger_who_does_not_take_the_answer_makes_room() {
    let requests = requests(NEVER);
    let signals: [Arc<Notify>; 2] = Default::default();
    let answers = signals.each_ref().map(|signal| {
        let place = requests.begin(Who::Stranger).unwrap();
        place.answer(
            Body::from("answer").into_response(),
            Some(HangUp(Arc::clone(signal))),
        )
    });
    let _place = requests.begin(Who::Stranger).unwrap();
    assert!(told(&signals[0]).await);
    assert!(!told(&signals[1]).await);
    drop(answers);
    let table = requests.table();
    assert_eq!((table.strangers.taken, table.strangers.line.len()), (1, 0));
}

#[tokio::test]
async fn an_account_may_take_its_time_with_an_answer() {
    let requests = requests(NEVER);
    let signal = Arc::<Notify>::default();
    let answers = [1, 1, 2].map(|id| {
        let place = requests.begin(Who::Account(id)).unwrap();
        place.answer(
            Body::from("answer").into_response(),
            Some(HangUp(Arc::clone(&signal))),
        )
    });
    let _refused = refused(requests.begin(Who::Account(3)));
    assert!(!told(&signal).await);
    drop(answers);
    assert_eq!(requests.table().accounts.taken, 0);
    // Without a connection, as in other tests, there is nobody to hang up on.
    let place = requests.begin(Who::Stranger).unwrap();
    let _answer = place.answer(Body::from("answer").into_response(), None);
    assert_eq!(requests.table().strangers.line.len(), 0);
}

#[tokio::test]
async fn a_body_on_its_way_says_how_long_it_is() {
    let requests = requests(NEVER);
    let place = requests.begin(Who::Stranger).unwrap();
    let body = place.receive(Request::new(Body::from("0123456789")));
    assert_eq!(body.body().size_hint().exact(), Some(10));
    assert!(!body.body().is_end_stream());
    let none = place.receive(Request::new(Body::empty()));
    assert!(none.body().is_end_stream());
}
